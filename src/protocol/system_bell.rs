use smithay::{
    delegate_xdg_system_bell,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::xdg_system_bell::XdgSystemBellHandler,
};
use tracing::debug;

use super::State;

impl XdgSystemBellHandler for State {
    fn ring(&mut self, surface: Option<WlSurface>) {
        let Some(surface) = surface else {
            debug!("ignored unassociated XDG system bell");
            return;
        };
        let (managed, changed) = self.shell.mark_toplevel_urgent(&surface);
        if !managed {
            debug!(
                surface = ?surface.id(),
                "ignored XDG system bell for an unmanaged surface"
            );
            return;
        }
        if changed {
            self.redraw_requested = true;
            debug!(
                surface = ?surface.id(),
                "marked an unfocused XDG toplevel urgent through system bell"
            );
        }
    }
}

delegate_xdg_system_bell!(State);
