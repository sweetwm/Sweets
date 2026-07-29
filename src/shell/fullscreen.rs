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
            .find(|view| view.surface() == surface)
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
        let changed = self.desktop.set_maximized(focused, maximized);
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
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
            .find(|view| view.surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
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

    pub(crate) fn minimize_focused(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(focused) = self.desktop.focused() else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.desktop.set_minimized(focused, true);
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn restore_last_minimized(&mut self) -> (bool, Option<KeyboardFocusChange>) {
        let Some(id) = self.desktop.restore_last_minimized() else {
            return (false, self.deliver_keyboard_focus());
        };
        let Some(workspace) = self.desktop.workspace_for_view(id) else {
            return (false, self.deliver_keyboard_focus());
        };
        self.desktop.switch_workspace(workspace);
        self.desktop.focus(id);
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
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
            .find(|view| view.surface() == surface)
            .map(View::id)
        else {
            return (false, self.deliver_keyboard_focus());
        };
        let changed = self.desktop.set_minimized(id, minimized);
        if changed {
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        }
        (changed, self.deliver_keyboard_focus())
    }

    pub(crate) fn fullscreen_output_names(&self) -> Vec<&str> {
        self.desktop.fullscreen_output_names()
    }

    pub(crate) fn fullscreen_at(&self, point: Point<f64, Logical>) -> bool {
        self.desktop.fullscreen_at((point.x, point.y))
    }
}
