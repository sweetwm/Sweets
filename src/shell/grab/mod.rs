use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{
    desktop::{AspectRatio, GrabKind, TiledMove, TiledMoveAnchor, TiledResize, ViewId},
    layout::LayoutRect,
};

use super::ShellState;

mod centering;
mod finish;
pub(in crate::shell) mod overview;
mod placement;
mod scroll;
mod tabs;

pub(crate) enum WindowGrabStart {
    Floating {
        view_id: ViewId,
        origin: LayoutRect,
        aspect: Option<AspectRatio>,
        drop: Option<TiledMove>,
    },
    TabPending {
        view_id: ViewId,
        pointer: (f64, f64),
        bar: LayoutRect,
    },
    Tiled(TiledMove),
    TiledResize(TiledResize),
}

#[derive(Clone, Copy)]
pub(crate) enum WindowGrabSource {
    Compositor {
        pointer: (f64, f64),
        keep_aspect: bool,
    },
    Client,
    Overview,
    TabPress {
        pointer: (f64, f64),
    },
    TabDetach,
}

impl WindowGrabStart {
    pub(crate) fn view_id(&self) -> ViewId {
        match self {
            Self::Floating { view_id, .. } | Self::TabPending { view_id, .. } => *view_id,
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
            Self::Tiled(_) | Self::TiledResize(_) | Self::TabPending { .. } => None,
        }
    }
}

impl ShellState {
    pub(crate) fn grab_target_for_surface(
        &self,
        surface: &WlSurface,
    ) -> Option<(LayoutRect, bool)> {
        let id = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(|view| view.id())?;
        self.presented_target(id)
            .map(|(outer, _)| (outer, self.desktop.is_floating(id)))
    }

    pub(crate) fn begin_window_grab(
        &mut self,
        surface: &WlSurface,
        kind: GrabKind,
        source: WindowGrabSource,
    ) -> Option<WindowGrabStart> {
        self.settle_transformed_presentations();
        let id = self
            .views
            .iter()
            .find(|view| view.root_surface() == surface)
            .map(|view| view.id())?;
        if let WindowGrabSource::TabPress { pointer } = source {
            return Some(WindowGrabStart::TabPending {
                view_id: id,
                pointer,
                bar: self.tab_press_region(id)?,
            });
        }
        let tiled = !self.desktop.is_floating(id);
        if tiled && kind == GrabKind::Move {
            // preserve the last frame the user actually saw before replacing a
            // cosmetic relayout with direct manipulation. Resize snapshots stay
            // held until their first immutable renderer copy exists
            self.capture_resize_presentation();
        } else {
            self.settle_window_movements();
            self.settle_window_resizes();
            self.settle_workspace_transitions();
        }
        if tiled {
            let grab = match kind {
                GrabKind::Move => {
                    let visual_origin = self.presented_target(id)?.0;
                    if matches!(source, WindowGrabSource::TabDetach) {
                        self.desktop.leave_group_member(id);
                    }
                    let cover_vacated_slot = self.desktop.tiled_move_needs_vacated_cover(id);
                    let anchor = match source {
                        WindowGrabSource::Compositor { pointer, .. } if self.drag_center_cursor => {
                            TiledMoveAnchor::CenterAt(pointer)
                        }
                        WindowGrabSource::Compositor { .. }
                        | WindowGrabSource::Client
                        | WindowGrabSource::Overview
                        | WindowGrabSource::TabPress { .. }
                        | WindowGrabSource::TabDetach => TiledMoveAnchor::Preserve,
                    };
                    let Some(mut grab) =
                        self.desktop
                            .begin_tiled_move_from_presentation(id, anchor, visual_origin)
                    else {
                        self.finish_resize_transactions();
                        return None;
                    };
                    if self.drag_toggle_floating
                        && matches!(
                            source,
                            WindowGrabSource::Compositor { .. } | WindowGrabSource::TabDetach
                        )
                    {
                        self.desktop.enable_move_placement(&mut grab);
                    }
                    // Centering travels from the last drawn rectangle.
                    self.begin_drag_centering(id, visual_origin);
                    if cover_vacated_slot {
                        self.begin_vacated_slot_presentation(id);
                    }
                    self.stage_resize_transaction();
                    Some(WindowGrabStart::Tiled(grab))
                }
                GrabKind::Resize(edges) => self.desktop.begin_tiled_resize(id, edges).map(|grab| {
                    self.tiled_resize = Some(id);
                    self.capture_resize_presentation();
                    WindowGrabStart::TiledResize(grab)
                }),
            }?;
            if matches!(kind, GrabKind::Resize(_)) {
                self.sync_toplevel_configures();
                self.reconfigure_popups_for_output();
            }
            return Some(grab);
        }

        let origin = self.desktop.begin_floating_grab(id)?;
        let keep_aspect = matches!(
            source,
            WindowGrabSource::Compositor {
                keep_aspect: true,
                ..
            }
        ) || self.desktop.keep_aspect_ratio(id);
        let aspect = (matches!(kind, GrabKind::Resize(_)) && keep_aspect)
            .then(|| {
                AspectRatio::from_outer(
                    origin.size,
                    self.desktop.border_width(id).saturating_mul(2),
                )
            })
            .flatten();
        if kind == GrabKind::Move && !self.desktop.begin_move_overlay(id) {
            return None;
        }
        if matches!(kind, GrabKind::Resize(_)) {
            self.floating_resize = Some(super::FloatingResize { view_id: id });
            self.capture_resize_presentation();
        }
        self.sync_toplevel_configures();
        self.reconfigure_popups_for_output();
        let drop = (self.drag_toggle_floating
            && kind == GrabKind::Move
            && matches!(source, WindowGrabSource::Compositor { .. }))
        .then(|| self.desktop.floating_move_drop(id, origin))
        .flatten();
        Some(WindowGrabStart::Floating {
            view_id: id,
            origin,
            aspect,
            drop,
        })
    }

    pub(crate) fn update_window_grab(
        &mut self,
        grab: &mut WindowGrabStart,
        kind: GrabKind,
        delta: (i32, i32),
        point: impl Into<crate::desktop::MovePoint>,
    ) -> bool {
        let point = point.into();
        if !self.start_detached_tab_move(grab, point.location) {
            return self.update_pending_tab_drop(grab, point);
        }
        let changed = match grab {
            WindowGrabStart::Tiled(grab) if kind == GrabKind::Move => {
                let previous_outer = self.desktop.target(grab.view_id());
                let changed = self.desktop.update_tiled_move(grab, delta);
                if changed {
                    self.follow_drag_centering(grab.view_id(), previous_outer);
                    if self.presentation.is_active() {
                        self.stage_resize_transaction();
                    }
                }
                changed
            }
            WindowGrabStart::TiledResize(grab) if matches!(kind, GrabKind::Resize(_)) => {
                let changed = self.desktop.update_tiled_resize(grab, delta);
                if changed {
                    self.stage_resize_transaction();
                }
                changed
            }
            WindowGrabStart::Floating {
                view_id,
                aspect,
                origin,
                ..
            } => {
                let changed = self
                    .desktop
                    .update_floating_grab(*view_id, *origin, kind, *aspect, delta, point);
                if changed && matches!(kind, GrabKind::Resize(_)) {
                    self.stage_resize_transaction();
                }
                changed
            }
            WindowGrabStart::Tiled(_)
            | WindowGrabStart::TiledResize(_)
            | WindowGrabStart::TabPending { .. } => false,
        };
        if !changed && self.overview_drag.is_none() {
            return kind == GrabKind::Move
                && grab
                    .tiled_drop()
                    .is_some_and(|drop| self.refresh_insert_hint(drop, point));
        }
        if kind == GrabKind::Move {
            // a move grab admits its dragged appearance only once it has
            // travelled, so a client titlebar press that never moves cannot
            // start a crossfade it immediately reverses
            self.desktop.mark_move_overlay_moved(grab.view_id());
            if let Some(drop) = grab.tiled_drop() {
                self.refresh_insert_hint(drop, point);
            } else {
                self.clear_insert_hint();
            }
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn cancel_window_grab_state(&mut self, grab: &WindowGrabStart, kind: GrabKind) {
        self.restore_presented_drag_strip();
        let view_id = grab.view_id();
        self.clear_insert_hint();
        if let WindowGrabStart::Tiled(grab) = grab {
            self.capture_resize_presentation();
            self.end_drag_centering(view_id);
            self.desktop.cancel_tiled_move(grab);
            self.stage_resize_transaction();
        } else if matches!(grab, WindowGrabStart::TiledResize(_)) {
            self.tiled_resize = None;
            self.finish_resize_transactions();
            self.reconfigure_popups_for_output();
        } else if kind == GrabKind::Move
            && let Some(origin) = grab.floating_origin()
        {
            self.capture_resize_presentation();
            if self.desktop.cancel_floating_move(view_id, origin) {
                self.stage_resize_transaction();
                self.reconfigure_popups_for_output();
            }
        }
        if self.cancel_floating_resize(view_id) {
            self.sync_toplevel_configure(view_id);
            self.reconfigure_popups_for_output();
        }
        self.desktop.clear_floating_snap();
    }

    pub(super) fn cancel_floating_resize(&mut self, view_id: ViewId) -> bool {
        if self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id)
        {
            self.floating_resize = None;
            self.finish_resize_transactions();
            return true;
        }
        false
    }

    pub(super) fn sync_floating_committed_size(
        &mut self,
        view_id: ViewId,
        committed_size: Option<(i32, i32)>,
    ) {
        if committed_size.is_some_and(|size| self.accept_floating_committed_size(view_id, size)) {
            self.reconfigure_popups_for_output();
        }
    }

    fn accept_floating_committed_size(&mut self, view_id: ViewId, size: (i32, i32)) -> bool {
        if self.views.iter().any(|view| {
            // Managed X11 geometry follows ConfigureWindow policy. A surface
            // buffer can still be the previous fullscreen/shrink size after
            // its covering fence hands off; it cannot resize the desktop
            view.id() == view_id && (view.is_x11() || view.opening_configure_pending())
        }) || !self.desktop.is_floating(view_id)
            || self
                .floating_resize
                .as_ref()
                .is_some_and(|resize| resize.view_id == view_id)
            || self.resize_request_owns_size(view_id)
        {
            return false;
        }
        self.desktop.sync_floating_committed_size(view_id, size)
    }
}
