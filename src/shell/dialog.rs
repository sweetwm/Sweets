use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::{ShellState, View};

impl ShellState {
    pub(crate) fn set_dialog_floating(&mut self, surface: &WlSurface) -> bool {
        let Some(id) = self.view_id(surface) else {
            return false;
        };
        if !self.desktop.set_dialog_floating(id) {
            return false;
        }
        self.finish_dialog_update();
        true
    }

    pub(crate) fn set_dialog_parent(&mut self, surface: &WlSurface, parent: &WlSurface) -> bool {
        let Some(id) = self.view_id(surface) else {
            return false;
        };
        let Some(parent) = self.view_id(parent) else {
            return self.set_dialog_floating(surface);
        };
        if !self.desktop.set_dialog_parent(id, parent) {
            return false;
        }
        self.finish_dialog_update();
        true
    }

    fn view_id(&self, surface: &WlSurface) -> Option<crate::desktop::ViewId> {
        self.views
            .iter()
            .find(|view| view.surface() == surface)
            .map(View::id)
    }

    fn finish_dialog_update(&mut self) {
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }
}
