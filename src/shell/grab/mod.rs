use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use crate::{
    desktop::{AspectRatio, GrabKind, TiledMove, TiledMoveAnchor, TiledResize, ViewId},
    layout::LayoutRect,
};

use super::ShellState;

mod centering;
pub(in crate::shell) mod overview;
mod tabs;

pub(crate) enum WindowGrabStart {
    Floating {
        view_id: ViewId,
        origin: LayoutRect,
        aspect: Option<AspectRatio>,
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
                    let Some(grab) =
                        self.desktop
                            .begin_tiled_move_from_presentation(id, anchor, visual_origin)
                    else {
                        self.finish_resize_transactions();
                        return None;
                    };
                    // the anchor may have moved the window under the pointer in
                    // one step. `visual_origin` is where it was actually drawn,
                    // so the grab travels from there; see `centering`.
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
        Some(WindowGrabStart::Floating {
            view_id: id,
            origin,
            aspect,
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
            return false;
        }
        if kind == GrabKind::Move {
            // a move grab admits its dragged appearance only once it has
            // travelled, so a client titlebar press that never moves cannot
            // start a crossfade it immediately reverses
            self.desktop.mark_move_overlay_moved(grab.view_id());
            if let WindowGrabStart::Tiled(grab) = grab {
                self.refresh_insert_hint(grab, point);
            }
        }
        self.reconfigure_popups_for_output();
        true
    }

    pub(crate) fn finish_window_grab(
        &mut self,
        grab: &WindowGrabStart,
        kind: GrabKind,
        point: impl Into<crate::desktop::MovePoint>,
    ) -> super::WindowGrabFinish {
        let point = point.into();
        let view_id = grab.view_id();
        if matches!(grab, WindowGrabStart::TabPending { .. }) {
            return self.finish_pending_tab_drop(grab, point);
        }
        let mut topology_changed = false;
        if let WindowGrabStart::Tiled(grab) = grab {
            // resolve against the visible bar before capture can settle its presentation
            let tab = self.drop_tab_under(point, Some(view_id));
            tracing::debug!(view = ?view_id, point = ?point.location, tab = ?tab.map(|hit| hit.target), "resolved window drop");
            self.clear_insert_hint();
            self.capture_resize_presentation();
            // a release lets go of what is on screen, which is the anchored
            // rectangle plus whatever centering residual is left.
            let drawn = self.end_drag_centering(view_id);
            let finish = self
                .desktop
                .finish_tiled_move(grab, point, tab.map(|hit| hit.target));
            let workspace_changed = finish.as_ref().map(|finish| finish.workspace_changed);
            topology_changed = workspace_changed.unwrap_or(false);
            let released_outer = finish
                .as_ref()
                .map(|finish| drawn.unwrap_or(finish.released_outer));
            if let Some(released_outer) = released_outer {
                self.retain_tiled_drop_release_presentation(view_id, released_outer);
            }
            // a successful drop starts from the pointer-controlled overlay,
            // not the last tiled slot. Hand it off as complete final-size
            // movement so the general resize snapshot path remains untouched.
            self.pending_layout_reposition =
                tiled_drop_reposition(view_id, workspace_changed, released_outer);
            self.stage_resize_transaction();
        } else if matches!(grab, WindowGrabStart::TiledResize(_)) {
            self.tiled_resize = None;
            self.finish_resize_transactions();
            self.reconfigure_popups_for_output();
        } else if kind == GrabKind::Move {
            let tab = self.drop_tab_under(point, Some(view_id));
            self.capture_resize_presentation();
            let joined = tab.and_then(|hit| self.desktop.join_floating_on_tab(view_id, hit.target));
            topology_changed =
                joined.unwrap_or_else(|| self.desktop.finish_floating_move(view_id, point));
            if joined.is_some() {
                self.pending_layout_reposition = super::relayout::LayoutRepositionPolicy::Fallback;
            }
            let committed_size = self
                .views
                .iter()
                .find(|view| view.id() == view_id)
                .and_then(|view| view.committed_size());
            let committed_size_changed = committed_size
                .is_some_and(|size| self.accept_floating_committed_size(view_id, size));
            if topology_changed || joined.is_some() {
                self.stage_resize_transaction();
            } else {
                self.finish_resize_transactions();
                if committed_size_changed {
                    self.reconfigure_popups_for_output();
                }
            }
        }
        let resizing = self
            .floating_resize
            .as_ref()
            .is_some_and(|resize| resize.view_id == view_id);
        if resizing {
            self.floating_resize = None;
            self.finish_resize_transactions();
            self.sync_toplevel_configure(view_id);
            self.reconfigure_popups_for_output();
        }
        self.desktop.clear_floating_snap();
        super::WindowGrabFinish {
            focus: self.deliver_keyboard_focus(),
            topology_changed,
        }
    }

    pub(crate) fn cancel_window_grab_state(&mut self, grab: &WindowGrabStart, kind: GrabKind) {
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
        if !self.desktop.is_floating(view_id)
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

fn tiled_drop_reposition(
    view_id: crate::desktop::ViewId,
    workspace_changed: Option<bool>,
    released_outer: Option<crate::layout::LayoutRect>,
) -> super::relayout::LayoutRepositionPolicy {
    match (workspace_changed, released_outer) {
        (Some(_), Some(released_outer)) => {
            super::relayout::LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: workspace_changed == Some(true),
            }
        }
        (Some(_), None) | (None, _) => super::relayout::LayoutRepositionPolicy::Disabled,
    }
}

#[cfg(test)]
mod tests {
    use super::{super::relayout::LayoutRepositionPolicy, tiled_drop_reposition};
    use crate::layout::LayoutRect;

    #[test]
    fn every_successful_tiled_drop_forces_position_handoff() {
        let view_id = crate::desktop::ViewId::for_test(1);
        let released_outer = LayoutRect::new((640, 180), (480, 720));
        assert_eq!(
            tiled_drop_reposition(view_id, Some(false), Some(released_outer)),
            LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: false,
            }
        );
        assert_eq!(
            tiled_drop_reposition(view_id, Some(true), Some(released_outer)),
            LayoutRepositionPolicy::ForceMouseDrop {
                view_id,
                source_location: released_outer.location,
                cross_output: true,
            }
        );
        assert_eq!(
            tiled_drop_reposition(view_id, None, None),
            LayoutRepositionPolicy::Disabled
        );
    }
}
