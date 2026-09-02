use smithay::{
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    wayland::xdg_toplevel_icon::XdgToplevelIconHandler,
};
use tracing::debug;

use super::State;

impl XdgToplevelIconHandler for State {
    fn set_icon(&mut self, _toplevel: XdgToplevel, surface: WlSurface) {
        debug!(
            surface = ?surface.id(),
            "staged an XDG toplevel icon for the next commit"
        );
    }
}
