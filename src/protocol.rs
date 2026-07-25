use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_output, delegate_shm, delegate_xdg_shell,
    desktop::utils::send_frames_surface_tree,
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::WmCapabilities,
        wayland_server::{
            Client, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason, GlobalId},
            protocol::{wl_buffer, wl_output::WlOutput, wl_seat, wl_surface::WlSurface},
        },
    },
    utils::{Logical, Serial, Size},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState as SmithayCompositorState,
        },
        output::OutputHandler,
        shell::xdg::{
            PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
        },
        shm::{ShmHandler, ShmState},
    },
};
use tracing::{debug, trace};

use crate::shell::{ShellState, SurfaceTransition};

pub(crate) struct State {
    compositor: SmithayCompositorState,
    shm: ShmState,
    xdg_shell: XdgShellState,
    shell: ShellState,
    disconnect_pending: Arc<AtomicBool>,
    output: Option<Output>,
    _output_global: Option<GlobalId>,
    redraw_requested: bool,
}

impl State {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        Self {
            compositor: SmithayCompositorState::new::<Self>(display),
            shm: ShmState::new::<Self>(display, []),
            xdg_shell: XdgShellState::new_with_capabilities::<Self>(
                display,
                std::iter::empty::<WmCapabilities>(),
            ),
            shell: ShellState::default(),
            disconnect_pending: Arc::new(AtomicBool::new(false)),
            output: None,
            _output_global: None,
            redraw_requested: false,
        }
    }

    pub(crate) fn register_output(
        &mut self,
        display: &DisplayHandle,
        output: Output,
        size: Size<i32, Logical>,
    ) {
        let global = output.create_global::<Self>(display);
        self.shell.set_output_size(size);
        self.output = Some(output);
        self._output_global = Some(global);
        self.redraw_requested = true;
    }

    pub(crate) fn new_connection_data(&self) -> ConnectionData {
        ConnectionData {
            compositor: CompositorClientState::default(),
            disconnect_pending: Arc::clone(&self.disconnect_pending),
        }
    }

    pub(crate) fn prune_disconnected_surfaces(&mut self) {
        if self.disconnect_pending.swap(false, Ordering::AcqRel) && self.shell.prune_dead() {
            self.redraw_requested = true;
        }
    }

    pub(crate) fn resize_output(&mut self, size: Size<i32, Logical>) {
        self.shell.set_output_size(size);
        self.redraw_requested = true;
    }

    pub(crate) fn take_redraw_requested(&mut self) -> bool {
        std::mem::take(&mut self.redraw_requested)
    }

    pub(crate) fn render_surfaces(&self) -> impl Iterator<Item = &WlSurface> {
        self.shell.render_surfaces()
    }

    pub(crate) fn send_frame_callbacks(&self, output: &Output, time: Duration) {
        for surface in self.shell.render_surfaces() {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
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
        match self.shell.handle_commit(surface) {
            SurfaceTransition::None => {}
            SurfaceTransition::Mapped(surface) => {
                if let Some(output) = &self.output {
                    output.enter(&surface);
                }
            }
            SurfaceTransition::Unmapped(surface) => {
                if let Some(output) = &self.output {
                    output.leave(&surface);
                }
            }
        }
        self.redraw_requested = true;
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        if self.shell.remove_surface(surface) {
            if let Some(output) = &self.output {
                output.leave(surface);
            }
            self.redraw_requested = true;
        }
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
            if let Some(output) = &self.output {
                output.leave(&surface);
            }
            self.redraw_requested = true;
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        if self.shell.remove_popup(&surface) {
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
