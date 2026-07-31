use smithay::reexports::wayland_server::Resource;
use tracing::trace;

use super::ShellState;

impl ShellState {
    pub(crate) fn set_toplevel_server_side_decoration(
        &mut self,
        surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
        configure: bool,
    ) -> bool {
        let Some(view) = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
        else {
            return false;
        };
        view.set_server_side_decoration(configure);
        true
    }

    pub(super) fn sync_toplevel_configures(&mut self) -> bool {
        if self.resize_transactions.is_active() {
            self.resize_transactions.defer_configure();
            return false;
        }
        self.sync_toplevel_configures_now()
    }

    pub(super) fn sync_toplevel_configures_now(&mut self) -> bool {
        let ids = self.views.iter().map(|view| view.id()).collect::<Vec<_>>();
        let mut changed = false;
        for id in ids {
            changed |= self.sync_toplevel_configure(id);
        }
        changed
    }

    pub(super) fn sync_toplevel_configure(&mut self, id: crate::desktop::ViewId) -> bool {
        if self.resize_transactions.is_active() {
            self.resize_transactions.defer_configure();
            return false;
        }
        let mapped = self.desktop.is_mapped(id);
        let target = if !mapped {
            self.desktop.initial_content_target(id)
        } else if self.desktop.is_minimized(id) {
            // An unconstrained configure lets a hidden client replace the reusable
            // slot-sized buffer with an arbitrary fallback before restore.
            self.views
                .iter()
                .find(|view| view.id() == id)
                .and_then(|view| view.presented_target().map(|(_, content)| content))
        } else {
            self.desktop.content_target(id)
        };
        self.sync_toplevel_configure_to(id, target).is_some()
    }

    pub(super) fn sync_toplevel_configure_to(
        &mut self,
        id: crate::desktop::ViewId,
        target: Option<crate::layout::LayoutRect>,
    ) -> Option<super::view::ConfigureEmission> {
        let mapped = self.desktop.is_mapped(id);
        let active = mapped && self.desktop.focused() == Some(id);
        let maximized = self.desktop.is_maximized(id);
        let fullscreen = self.desktop.is_fullscreen(id);
        let tiled = !fullscreen && !maximized && !self.desktop.is_floating(id);
        let resizing = self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == id);
        let view = self.views.iter_mut().find(|view| view.id() == id)?;
        let emission =
            view.sync_configure(target, active, tiled, maximized, fullscreen, resizing)?;
        trace!(
            view = ?view.id(),
            kind = view.kind().label(),
            surface = ?view.root_surface().id(),
            ?emission,
            ?target,
            active,
            tiled,
            maximized,
            fullscreen,
            resizing,
            "configured managed toplevel"
        );
        Some(emission)
    }
}
