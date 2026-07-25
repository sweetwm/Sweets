use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{
    desktop::{GrabKind, ViewId},
    layout::LayoutRect,
};

use super::ShellState;

pub(crate) struct WindowGrabStart {
    pub(crate) view_id: ViewId,
    pub(crate) origin: LayoutRect,
}

impl ShellState {
    pub(crate) fn target_for_surface(&self, surface: &WlSurface) -> Option<LayoutRect> {
        let id = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())?;
        self.desktop.target(id)
    }

    pub(crate) fn set_dialog_floating(&mut self, surface: &WlSurface) -> bool {
        let Some(id) = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())
        else {
            return false;
        };
        if !self.desktop.set_dialog_floating(id) {
            return false;
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn begin_window_grab(&mut self, surface: &WlSurface) -> Option<WindowGrabStart> {
        let id = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())?;
        let origin = self.desktop.begin_floating_grab(id)?;
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        Some(WindowGrabStart {
            view_id: id,
            origin,
        })
    }

    pub(crate) fn update_window_grab(
        &mut self,
        grab: &WindowGrabStart,
        kind: GrabKind,
        delta: (i32, i32),
    ) -> bool {
        if !self
            .desktop
            .update_floating_grab(grab.view_id, grab.origin, kind, delta)
        {
            return false;
        }
        if matches!(kind, GrabKind::Resize(_)) {
            if self
                .floating_resize
                .as_ref()
                .is_none_or(|resize| resize.view_id != grab.view_id)
            {
                self.floating_resize = Some(super::FloatingResize {
                    view_id: grab.view_id,
                    configure_in_flight: false,
                });
            }
            let in_flight = self
                .floating_resize
                .as_ref()
                .is_some_and(|resize| resize.configure_in_flight);
            if !in_flight {
                let sent = self.sync_toplevel_configure(grab.view_id);
                if let Some(resize) = self.floating_resize.as_mut() {
                    resize.configure_in_flight = sent;
                }
            }
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn finish_window_grab(&mut self, view_id: ViewId) -> bool {
        let resizing = self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id);
        if resizing {
            self.floating_resize = None;
            self.sync_toplevel_configure(view_id);
        }
        self.desktop.is_mapped(view_id)
    }

    pub(crate) fn cancel_window_grab_state(&mut self, view_id: ViewId) {
        self.cancel_floating_resize(view_id);
    }

    pub(super) fn cancel_floating_resize(&mut self, view_id: ViewId) {
        if self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id)
        {
            self.floating_resize = None;
        }
    }

    pub(super) fn handle_floating_resize_commit(&mut self, view_id: ViewId) {
        let Some(resize) = self
            .floating_resize
            .as_mut()
            .filter(|resize| resize.view_id == view_id)
        else {
            return;
        };
        resize.configure_in_flight = false;
        let sent = self.sync_toplevel_configure(view_id);
        if let Some(resize) = self.floating_resize.as_mut() {
            resize.configure_in_flight = sent;
        }
    }

    pub(super) fn sync_floating_committed_size(
        &mut self,
        view_id: ViewId,
        committed_size: Option<(i32, i32)>,
    ) {
        if self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id)
        {
            return;
        }
        if committed_size
            .is_some_and(|size| self.desktop.sync_floating_committed_size(view_id, size))
        {
            self.reconfigure_popups_for_output();
        }
    }
}
