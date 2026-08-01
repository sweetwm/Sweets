use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    xwayland::{X11Surface, xwm::WmWindowType},
};
use tracing::info;

use crate::shell::{ShellState, View};

impl ShellState {
    pub(crate) fn refresh_x11_relationships(&mut self, window: u32) {
        let Some((id, surface)) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .and_then(|view| view.x11_surface().map(|surface| (view.id(), surface)))
            .or_else(|| {
                self.pending_x11
                    .iter()
                    .find(|pending| pending.surface.window_id() == window)
                    .map(|pending| (pending.id, pending.surface.clone()))
            })
        else {
            return;
        };
        self.apply_x11_dialog_policy(id, &surface);
        self.sync_toplevel_configures();
    }

    pub(super) fn apply_x11_dialog_policy(
        &mut self,
        id: crate::desktop::ViewId,
        surface: &X11Surface,
    ) {
        if let Some(parent) = surface.is_transient_for()
            && let Some(parent) = self
                .views
                .iter()
                .find(|view| view.x11_window_id() == Some(parent))
                .map(View::id)
                .or_else(|| {
                    self.pending_x11
                        .iter()
                        .find(|pending| pending.surface.window_id() == parent)
                        .map(|pending| pending.id)
                })
            && self.desktop.set_dialog_parent(id, parent)
        {
            return;
        }
        let floating = surface.is_transient_for().is_some()
            || surface.is_popup()
            || matches!(
                surface.window_type(),
                Some(
                    WmWindowType::Dialog
                        | WmWindowType::Splash
                        | WmWindowType::Toolbar
                        | WmWindowType::Utility
                )
            );
        if floating {
            self.desktop.set_dialog_floating(id);
        }
    }

    pub(super) fn remove_managed_x11_representation(&mut self, window: u32) -> Option<WlSurface> {
        if let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        {
            let pending = self.pending_x11.remove(index);
            self.desktop.remove_view(pending.id);
            return pending.root;
        }
        let index = self
            .views
            .iter()
            .position(|view| view.x11_window_id() == Some(window))?;
        self.capture_resize_presentation();
        let view = self.views.remove(index);
        let root = view.root_surface().clone();
        self.cancel_floating_resize(view.id());
        self.desktop.remove_view(view.id());
        self.forget_resize_view(view.id());
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        info!(window, surface = ?root.id(), "transitioned managed X11 representation to unmanaged");
        Some(root)
    }

    pub(super) fn publish_x11(&mut self, window: u32) -> Option<WlSurface> {
        let index = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window && pending.root.is_some())?;
        let pending = self.pending_x11.remove(index);
        let root = pending.root?;
        let view = View::new_x11(pending.id, pending.surface.clone(), root.clone());
        info!(
            view = ?view.id(),
            window,
            surface = ?root.id(),
            title = %pending.surface.title(),
            class = %pending.surface.class(),
            instance = %pending.surface.instance(),
            pid = ?pending.surface.pid(),
            startup_id = ?pending.surface.startup_id(),
            "published complete managed X11 view"
        );
        self.views.push(view);
        Some(root)
    }
}
