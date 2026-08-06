use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use super::{KeyboardFocusChange, ShellState, View};

impl ShellState {
    pub(crate) fn toggle_focused_fullscreen(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let fullscreen = !self.desktop.is_fullscreen(focused);
        let changed = self.desktop.set_fullscreen(focused, None, fullscreen);
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_fullscreen(
        &mut self,
        surface: &WlSurface,
        requested_output: Option<&str>,
        fullscreen: bool,
        force_configure: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self
            .desktop
            .set_fullscreen(id, requested_output, fullscreen);
        let configured = self.sync_toplevel_configure(id);
        if force_configure && !configured {
            self.views
                .iter()
                .find(|view| view.id() == id)
                .filter(|_| self.desktop.is_mapped(id))
                .map(View::send_configure);
        }
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn toggle_focused_maximized(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let maximized = !self.desktop.is_maximized(focused);
        // Entry needs a covering buffer; exit only joins when reversing an
        // in-flight entry whose held presentation must not be bypassed.
        let changed = if maximized || self.resize_transactions.is_active() {
            self.set_maximized_transactional(focused, maximized)
        } else {
            let changed = self.desktop.set_maximized(focused, false);
            if changed {
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
            }
            changed
        };
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_maximized(
        &mut self,
        surface: &WlSurface,
        maximized: bool,
        force_configure: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let state_changed = maximized != self.desktop.is_maximized(id);
        if state_changed && (maximized || self.resize_transactions.is_active()) {
            let changed = self.set_maximized_transactional(id, maximized);
            return (changed, self.deliver_keyboard_focus());
        }
        let changed = self.desktop.set_maximized(id, maximized);
        let configured = self.sync_toplevel_configure(id);
        if force_configure && !configured {
            self.views
                .iter()
                .find(|view| view.id() == id)
                .filter(|_| self.desktop.is_mapped(id))
                .map(View::send_configure);
        }
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
        (changed, self.deliver_keyboard_focus())
    }

    fn set_maximized_transactional(&mut self, id: crate::desktop::ViewId, maximized: bool) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.set_maximized(id, maximized) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        if !self.resize_transactions.is_active() {
            self.reconfigure_popups_for_output();
        }
        true
    }

    pub(crate) fn minimize_focused(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.set_minimized_transactional(focused, true);
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn restore_last_minimized(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        self.capture_resize_presentation();
        let Some(id) = self.desktop.restore_last_minimized() else {
            self.finish_resize_transactions();
            return (false, self.deliver_keyboard_focus());
        };
        if let Some(workspace) = self.desktop.workspace_for_view(id) {
            if let Some(workspace) = workspace.numbered() {
                self.desktop.switch_workspace(workspace);
            } else {
                self.desktop.show_special_workspace();
            }
        }
        self.desktop.focus(id);
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        (true, self.deliver_keyboard_focus())
    }

    pub(crate) fn set_toplevel_minimized(
        &mut self,
        surface: &WlSurface,
        minimized: bool,
    ) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.set_minimized_transactional(id, minimized);
        (changed, self.deliver_keyboard_focus())
    }

    pub(super) fn set_minimized_transactional(
        &mut self,
        id: crate::desktop::ViewId,
        minimized: bool,
    ) -> bool {
        self.capture_resize_presentation();
        if !self.desktop.set_minimized(id, minimized) {
            self.finish_resize_transactions();
            return false;
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        true
    }

    pub(crate) fn fullscreen_output_names(&self) -> Vec<&str> {
        self.desktop.fullscreen_output_names()
    }

    pub(crate) fn fullscreen_at(&self, point: Point<f64, Logical>) -> bool {
        self.desktop.fullscreen_at((point.x, point.y))
    }
}
