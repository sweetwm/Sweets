use smithay::{
    delegate_xdg_decoration,
    reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1,
    wayland::shell::xdg::{ToplevelSurface, decoration::XdgDecorationHandler},
};

use super::State;

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.shell
            .set_toplevel_server_side_decoration(toplevel.wl_surface(), false);
    }

    fn request_mode(
        &mut self,
        toplevel: ToplevelSurface,
        _mode: zxdg_toplevel_decoration_v1::Mode,
    ) {
        self.shell
            .set_toplevel_server_side_decoration(toplevel.wl_surface(), true);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.shell
            .set_toplevel_server_side_decoration(toplevel.wl_surface(), true);
    }
}

delegate_xdg_decoration!(State);
