use smithay::{
    delegate_commit_timing, delegate_fifo, delegate_fractional_scale, delegate_presentation,
    delegate_viewporter, reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::fractional_scale::FractionalScaleHandler,
};

use super::State;

delegate_presentation!(State);
delegate_fifo!(State);
delegate_commit_timing!(State);
delegate_viewporter!(State);

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.sync_fractional_scale_subscription(&surface);
    }
}

delegate_fractional_scale!(State);
