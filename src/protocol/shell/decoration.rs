use smithay::{
    reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1,
    wayland::shell::xdg::{ToplevelSurface, decoration::XdgDecorationHandler},
};

use super::State;
use tracing::debug;

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.shell
            .set_toplevel_decoration(toplevel.wl_surface(), false);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: zxdg_toplevel_decoration_v1::Mode) {
        let selected = self
            .shell
            .set_toplevel_decoration(toplevel.wl_surface(), true);
        if let Some(selected) = selected {
            let requested_client = mode == zxdg_toplevel_decoration_v1::Mode::ClientSide;
            if requested_client != (selected == sweets_config::DecorationPreference::Client) {
                debug!(requested = ?mode, selected = selected.as_str(), "declined XDG decoration mode request by window policy");
            }
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.shell
            .set_toplevel_decoration(toplevel.wl_surface(), true);
    }

    fn decoration_destroyed(&mut self, _toplevel: ToplevelSurface) {
        // Smithay resets the committed decoration mode before this callback.
        // Sweets keeps no negotiated SSD state; retain the opening preference
        // for a later decoration object without restoring the destroyed mode.
    }
}
