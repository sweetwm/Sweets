use smithay::reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface};

use super::{ShellState, View};

impl ShellState {
    pub(crate) fn retain_dialog_focus_on_pointer_entry(&self, surface: &WlSurface) -> bool {
        let Some(candidate) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        let Some(focused) = self.desktop.focused().and_then(|focused| {
            self.views
                .iter()
                .find(|view| view.id() == focused && self.desktop.is_floating(focused))
        }) else {
            return false;
        };
        // some synchronous toolkit dialogs omit both an XDG parent and the
        // dialog hint. Their immutable app ID plus constraint-driven floating
        // is the only stable relationship available to hover-focus policy.
        let same_client = focused
            .root_surface()
            .id()
            .same_client_as(&candidate.root_surface().id());
        let same_app_id = focused
            .opening_app_id()
            .zip(candidate.opening_app_id())
            .is_some_and(|(focused, candidate)| !focused.is_empty() && focused == candidate);
        focused.id() != candidate.id()
            && focused.is_dialog_like_for_pointer_focus()
            && (same_client || same_app_id)
    }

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
