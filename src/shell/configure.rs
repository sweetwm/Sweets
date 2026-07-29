use smithay::reexports::wayland_server::Resource;
use tracing::trace;

use super::ShellState;

impl ShellState {
    pub(super) fn sync_toplevel_configures(&mut self) -> bool {
        let ids = self.views.iter().map(|view| view.id()).collect::<Vec<_>>();
        let mut changed = false;
        for id in ids {
            changed |= self.sync_toplevel_configure(id);
        }
        changed
    }

    pub(super) fn sync_toplevel_configure(&mut self, id: crate::desktop::ViewId) -> bool {
        let mapped = self.desktop.is_mapped(id);
        let target = if mapped {
            self.desktop.content_target(id)
        } else {
            self.desktop.initial_content_target(id)
        };
        let active = mapped && self.desktop.focused() == Some(id);
        let maximized = self.desktop.is_maximized(id);
        let fullscreen = self.desktop.is_fullscreen(id);
        let tiled = !fullscreen && !maximized && !self.desktop.is_floating(id);
        let resizing = self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == id);
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            return false;
        };
        let Some(serial) =
            view.sync_configure(target, active, tiled, maximized, fullscreen, resizing)
        else {
            return false;
        };
        trace!(
            view = ?view.id(),
            surface = ?view.surface().id(),
            ?serial,
            ?target,
            active,
            tiled,
            maximized,
            fullscreen,
            resizing,
            "configured XDG toplevel"
        );
        true
    }
}
