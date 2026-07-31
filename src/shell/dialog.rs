use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::{ShellState, View};

impl ShellState {
    pub(crate) fn sync_toplevel_parent(&mut self, surface: &WlSurface) -> bool {
        let Some(parent) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(View::parent_surface)
        else {
            return false;
        };
        self.set_dialog_parent(surface, &parent)
    }

    pub(crate) fn toplevel_has_parent(&self, surface: &WlSurface) -> bool {
        self.views
            .iter()
            .find(|view| view.root_surface() == surface)
            .and_then(View::parent_surface)
            .is_some()
    }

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
            .find(|view| view.root_surface() == surface)
            .map(View::id)
    }

    fn finish_dialog_update(&mut self) {
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
    }
}
