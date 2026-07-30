use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{
    desktop::{GrabKind, TiledMove, TiledResize, ViewId},
    layout::LayoutRect,
};

use super::ShellState;

pub(crate) enum WindowGrabStart {
    Floating { view_id: ViewId, origin: LayoutRect },
    Tiled(TiledMove),
    TiledResize(TiledResize),
}

impl WindowGrabStart {
    pub(crate) fn view_id(&self) -> ViewId {
        match self {
            Self::Floating { view_id, .. } => *view_id,
            Self::Tiled(grab) => grab.view_id(),
            Self::TiledResize(grab) => grab.view_id(),
        }
    }

    pub(crate) fn grab_kind(&self, requested: GrabKind) -> GrabKind {
        match self {
            Self::TiledResize(grab) => GrabKind::Resize(grab.edges()),
            _ => requested,
        }
    }

    fn floating_origin(&self) -> Option<LayoutRect> {
        match self {
            Self::Floating { origin, .. } => Some(*origin),
            Self::Tiled(_) | Self::TiledResize(_) => None,
        }
    }
}

impl ShellState {
    pub(crate) fn target_for_surface(&self, surface: &WlSurface) -> Option<LayoutRect> {
        let id = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())?;
        self.presented_target(id).map(|(outer, _)| outer)
    }

    pub(crate) fn begin_window_grab(
        &mut self,
        surface: &WlSurface,
        kind: GrabKind,
    ) -> Option<WindowGrabStart> {
        let id = self
            .views
            .iter()
            .find(|view| view.surface() == surface)
            .map(|view| view.id())?;
        if !self.desktop.is_floating(id) {
            let grab = match kind {
                GrabKind::Move => self
                    .desktop
                    .begin_tiled_move(id)
                    .map(WindowGrabStart::Tiled),
                GrabKind::Resize(edges) => self.desktop.begin_tiled_resize(id, edges).map(|grab| {
                    self.tiled_resize = Some(id);
                    self.capture_resize_presentation();
                    WindowGrabStart::TiledResize(grab)
                }),
            }?;
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
            return Some(grab);
        }

        let origin = self.desktop.begin_floating_grab(id)?;
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        Some(WindowGrabStart::Floating {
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
        let changed = match grab {
            WindowGrabStart::Tiled(grab) if kind == GrabKind::Move => {
                self.desktop.update_tiled_move(grab, delta)
            }
            WindowGrabStart::TiledResize(grab) if matches!(kind, GrabKind::Resize(_)) => {
                let changed = self.desktop.update_tiled_resize(grab, delta);
                if changed {
                    self.stage_resize_transaction();
                }
                changed
            }
            WindowGrabStart::Floating { view_id, .. } => {
                let Some(origin) = grab.floating_origin() else {
                    return false;
                };
                self.desktop
                    .update_floating_grab(*view_id, origin, kind, delta)
            }
            WindowGrabStart::Tiled(_) | WindowGrabStart::TiledResize(_) => false,
        };
        if !changed {
            return false;
        }
        if matches!(grab, WindowGrabStart::Floating { .. }) && matches!(kind, GrabKind::Resize(_)) {
            if self
                .floating_resize
                .as_ref()
                .is_none_or(|resize| resize.view_id != grab.view_id())
            {
                self.floating_resize = Some(super::FloatingResize {
                    view_id: grab.view_id(),
                    configure_in_flight: false,
                });
            }
            let in_flight = self
                .floating_resize
                .as_ref()
                .is_some_and(|resize| resize.configure_in_flight);
            if !in_flight {
                let sent = self.sync_toplevel_configure(grab.view_id());
                if let Some(resize) = self.floating_resize.as_mut() {
                    resize.configure_in_flight = sent;
                }
            }
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn finish_window_grab(&mut self, grab: &WindowGrabStart, point: (f64, f64)) -> bool {
        let view_id = grab.view_id();
        if let WindowGrabStart::Tiled(grab) = grab {
            self.desktop.finish_tiled_move(grab, point);
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        } else if matches!(grab, WindowGrabStart::TiledResize(_)) {
            self.tiled_resize = None;
            self.finish_resize_transactions();
            self.reconfigure_popups_for_output();
        }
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

    pub(crate) fn cancel_window_grab_state(&mut self, grab: &WindowGrabStart) {
        let view_id = grab.view_id();
        if let WindowGrabStart::Tiled(grab) = grab {
            self.desktop.cancel_tiled_move(grab);
            self.sync_toplevel_configures();
            self.reconfigure_popups_for_output();
        } else if matches!(grab, WindowGrabStart::TiledResize(_)) {
            self.tiled_resize = None;
            self.finish_resize_transactions();
            self.reconfigure_popups_for_output();
        }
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
