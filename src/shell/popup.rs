use smithay::{
    backend::renderer::utils::with_renderer_surface_state, reexports::wayland_server::Resource,
    wayland::shell::xdg::PopupSurface,
};
use tracing::{debug, trace, warn};

pub(super) struct Popup {
    pub(super) surface: PopupSurface,
    pub(super) mapped: bool,
}

impl Popup {
    pub(super) fn new(surface: PopupSurface) -> Self {
        Self {
            surface,
            mapped: false,
        }
    }

    pub(super) fn handle_commit(&mut self) {
        if !self.surface.is_initial_configure_sent() {
            match self.surface.send_configure() {
                Ok(serial) => {
                    trace!(
                        surface = ?self.surface.wl_surface().id(),
                        ?serial,
                        "sent initial XDG popup configure"
                    );
                }
                Err(error) => {
                    warn!(
                        surface = ?self.surface.wl_surface().id(),
                        %error,
                        "failed to send initial XDG popup configure"
                    );
                    return;
                }
            }
        }

        let mapped = with_renderer_surface_state(self.surface.wl_surface(), |state| {
            state.buffer().is_some()
        })
        .unwrap_or(false);
        if mapped != self.mapped {
            self.mapped = mapped;
            debug!(
                surface = ?self.surface.wl_surface().id(),
                mapped,
                "changed XDG popup map state"
            );
        } else {
            trace!(
                surface = ?self.surface.wl_surface().id(),
                mapped,
                "committed XDG popup"
            );
        }
    }
}
