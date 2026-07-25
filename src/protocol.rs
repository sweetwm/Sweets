use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_output, delegate_shm, delegate_xdg_dialog,
    desktop::{PopupGrab, PopupManager, PopupUngrabStrategy},
    input::{
        Seat, SeatState,
        keyboard::{Error as KeyboardError, KeyboardHandle, XkbConfig},
        pointer::PointerHandle,
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities,
        wayland_server::{
            Client, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason, GlobalId},
            protocol::{wl_buffer, wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
    utils::SERIAL_COUNTER,
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
        },
        output::OutputHandler,
        selection::data_device::DataDeviceState,
        shell::xdg::{XdgShellState, dialog::XdgDialogState},
        shm::{ShmHandler, ShmState},
    },
};
use tracing::{debug, trace};

use crate::{
    input::InputState,
    shell::{KeyboardFocusChange, ShellState, SurfaceTransition},
};

mod actions;
mod output;
mod pointer;
mod seat;
mod window_grab;
mod xdg;

pub(crate) struct State {
    compositor: SmithayCompositorState,
    shm: ShmState,
    xdg_shell: XdgShellState,
    _xdg_dialog: XdgDialogState,
    shell: ShellState,
    disconnect_pending: Arc<AtomicBool>,
    display_handle: DisplayHandle,
    data_device: DataDeviceState,
    seat_state: SeatState<Self>,
    seat: Seat<Self>,
    keyboard: KeyboardHandle<Self>,
    pointer: PointerHandle<Self>,
    popup_manager: PopupManager,
    popup_grab: Option<ActivePopupGrab>,
    window_grab_ended: bool,
    window_grab_cancelled: bool,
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
            _xdg_dialog: XdgDialogState::new::<Self>(display),
            shell: ShellState::default(),
            disconnect_pending: Arc::new(AtomicBool::new(false)),
            display_handle: display.clone(),
            data_device: DataDeviceState::new::<Self>(display),
            seat_state,
            seat,
            keyboard,
            pointer,
            popup_manager: PopupManager::default(),
            popup_grab: None,
            window_grab_ended: false,
            window_grab_cancelled: false,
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
            self.cancel_window_grab();
            if self.shell.prune_dead() {
                self.redraw_requested = true;
                self.repair_keyboard_focus();
            }
            self.repair_pointer();
        }
    }

    pub(crate) fn cleanup_popups(&mut self) {
        self.popup_manager.cleanup();
        let ended = self
            .popup_grab
            .as_ref()
            .is_some_and(|active| active.grab.has_ended());
        if !ended {
            return;
        }

        let grab = self.popup_grab.take();
        if let Some(active) = grab {
            let serial = active.grab.serial();
            let pointer = self.pointer.clone();
            if pointer.has_grab(serial) {
                pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
            }
            let keyboard = self.keyboard.clone();
            if keyboard.has_grab(serial) {
                keyboard.unset_grab(self);
            }
        }
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn take_redraw_requested(&mut self) -> bool {
        std::mem::take(&mut self.redraw_requested)
    }

    pub(crate) fn scene_surfaces(&self) -> Vec<crate::shell::SceneSurface> {
        self.shell.scene_surfaces()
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

    fn end_popup_grab_for_root(&mut self, root: &WlSurface) {
        if let Some(active) = self
            .popup_grab
            .as_mut()
            .filter(|active| active.root == *root)
        {
            active.grab.ungrab(PopupUngrabStrategy::All);
        }
    }
}

struct ActivePopupGrab {
    root: WlSurface,
    grab: PopupGrab<State>,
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
        self.popup_manager.commit(surface);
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
                self.cancel_window_grab_for_surface(&surface);
                self.dismiss_popups_for_root(&surface);
                if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                    output.leave(&surface);
                }
                true
            }
            SurfaceTransition::PopupMapped(surface) => {
                if let Some(output) = self.outputs.first().map(|entry| &entry.output) {
                    output.enter(&surface);
                }
                true
            }
            SurfaceTransition::PopupUnmapped(surface) => {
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
        self.cancel_window_grab_for_surface(surface);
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

impl OutputHandler for State {
    fn output_bound(&mut self, _output: Output, _wl_output: WlOutput) {}
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_xdg_dialog!(State);
