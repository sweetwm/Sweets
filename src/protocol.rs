use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_output, delegate_shm, delegate_xdg_shell,
    input::{
        SeatState,
        keyboard::{Error as KeyboardError, KeyboardHandle, XkbConfig},
        pointer::PointerHandle,
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities,
        wayland_server::{
            Client, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason, GlobalId},
            protocol::{wl_buffer, wl_output::WlOutput, wl_seat, wl_surface::WlSurface},
        },
    },
    utils::{SERIAL_COUNTER, Serial},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
        },
        output::OutputHandler,
        selection::data_device::DataDeviceState,
        shell::xdg::{
            PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
        },
        shm::{ShmHandler, ShmState},
    },
};
use tracing::{debug, trace};

use crate::{
    input::InputState,
    shell::{KeyboardFocusChange, ShellState, SurfaceTransition},
};

mod output;
mod pointer;
mod seat;

pub(crate) struct State {
    compositor: SmithayCompositorState,
    shm: ShmState,
    xdg_shell: XdgShellState,
    shell: ShellState,
    disconnect_pending: Arc<AtomicBool>,
    display_handle: DisplayHandle,
    data_device: DataDeviceState,
    seat_state: SeatState<Self>,
    keyboard: KeyboardHandle<Self>,
    pointer: PointerHandle<Self>,
    input: InputState,
    outputs: Vec<output::RegisteredOutput>,
    retired_output_globals: Vec<GlobalId>,
    redraw_requested: bool,
}

impl State {
    pub(crate) fn new(display: &DisplayHandle) -> Result<Self, KeyboardError> {
        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(display, "sweets");
        let keyboard = seat.add_keyboard(XkbConfig::default(), 200, 25)?;
        let pointer = seat.add_pointer();

        Ok(Self {
            compositor: SmithayCompositorState::new::<Self>(display),
            shm: ShmState::new::<Self>(display, []),
            xdg_shell: XdgShellState::new_with_capabilities::<Self>(
                display,
                std::iter::empty::<WmCapabilities>(),
            ),
            shell: ShellState::default(),
            disconnect_pending: Arc::new(AtomicBool::new(false)),
            display_handle: display.clone(),
            data_device: DataDeviceState::new::<Self>(display),
            seat_state,
            keyboard,
            pointer,
            input: InputState::default(),
            outputs: Vec::new(),
            retired_output_globals: Vec::new(),
            redraw_requested: false,
        })
    }

    pub(crate) fn new_connection_data(&self) -> ConnectionData {
        ConnectionData {
            compositor: CompositorClientState::default(),
            disconnect_pending: Arc::clone(&self.disconnect_pending),
        }
    }

    pub(crate) fn prune_disconnected_surfaces(&mut self) {
        if self.disconnect_pending.swap(false, Ordering::AcqRel) {
            if self.shell.prune_dead() {
                self.redraw_requested = true;
                self.repair_keyboard_focus();
            }
            self.repair_pointer();
        }
    }

    pub(crate) fn take_redraw_requested(&mut self) -> bool {
        std::mem::take(&mut self.redraw_requested)
    }

    pub(crate) fn render_surfaces(&self) -> impl Iterator<Item = &WlSurface> {
        self.shell.render_surfaces()
    }

    pub(crate) fn keyboard(&self) -> KeyboardHandle<Self> {
        self.keyboard.clone()
    }

    pub(crate) fn input_state(&mut self) -> &mut InputState {
        &mut self.input
    }

    fn repair_keyboard_focus(&mut self) {
        let change = self.shell.repair_keyboard_focus();
        self.apply_keyboard_focus(change);
    }

    fn apply_keyboard_focus(&mut self, change: Option<KeyboardFocusChange>) {
        let Some(change) = change else { return };
        let focus = match change {
            KeyboardFocusChange::Set(surface) => Some(surface),
            KeyboardFocusChange::Clear => None,
        };
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        self.redraw_requested = true;
    }
}

pub(crate) struct ConnectionData {
    compositor: CompositorClientState,
    disconnect_pending: Arc<AtomicBool>,
}

impl ClientData for ConnectionData {
    fn initialized(&self, _client_id: ClientId) {
        trace!("initialized Wayland client");
    }

    fn disconnected(&self, _client_id: ClientId, reason: DisconnectReason) {
        self.disconnect_pending.store(true, Ordering::Release);
        debug!(?reason, "disconnected Wayland client");
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut SmithayCompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // The listening socket is the only client insertion path until XWayland
        // support, and it always attaches ConnectionData.
        client
            .get_data::<ConnectionData>()
            .map(|data| &data.compositor)
            .unwrap_or_else(|| unreachable!("Sweets registers every client with ConnectionData"))
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.handle_cursor_surface_commit(surface);
        let repair_pointer = match self.shell.handle_commit(surface) {
            SurfaceTransition::None => false,
            SurfaceTransition::Mapped(surface) => {
                if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                    output.enter(&surface);
                }
                let change = self.shell.focus_toplevel(&surface);
                self.apply_keyboard_focus(change);
                true
            }
            SurfaceTransition::Unmapped(surface) => {
                if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                    output.leave(&surface);
                }
                true
            }
        };
        self.repair_keyboard_focus();
        if repair_pointer {
            self.repair_pointer();
        }
        self.redraw_requested = true;
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        self.forget_cursor_surface(surface);
        if self.shell.remove_surface(surface) {
            if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                output.leave(surface);
            }
            self.repair_keyboard_focus();
        }
        self.repair_pointer();
        self.redraw_requested = true;
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.shell.add_toplevel(surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        self.shell.add_popup(surface, positioner);
    }

    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        trace!(
            surface = ?surface.wl_surface().id(),
            ?serial,
            "ignored XDG popup grab before seat support"
        );
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.shell.reposition_popup(&surface, positioner, token);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(surface) = self.shell.remove_toplevel(&surface) {
            if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                output.leave(&surface);
            }
            self.repair_keyboard_focus();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        if self.shell.remove_popup(&surface) {
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }
}

impl OutputHandler for State {
    fn output_bound(&mut self, _output: Output, _wl_output: WlOutput) {}
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_xdg_shell!(State);
