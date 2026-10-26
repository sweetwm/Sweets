use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceRef};
use crate::layout::LayoutRect;

mod candidate;
mod drop;
mod entry;
mod group;
mod intent;
mod point;
pub(in crate::desktop) use group::reorder_drop_members;
pub(crate) use intent::MoveDropIntent;
pub(crate) use point::MovePoint;

/// the window one pointer move grab is carrying, and whether that grab has
/// travelled yet
#[derive(Clone, Copy)]
pub(super) struct MoveOverlay {
    view_id: ViewId,
    moved: bool,
}

// a tiled drag needs a free-moving render target while the authoritative
// layout temporarily assigns its slot to the remaining tiled views.
#[derive(Clone, Copy)]
pub(super) struct TiledMoveVisual {
    pub(super) view_id: ViewId,
    pub(super) target: LayoutRect,
    pub(super) group: Option<super::GroupId>,
}

pub(crate) struct TiledMove {
    view_id: ViewId,
    workspace: WorkspaceRef,
    members: Vec<ViewId>,
    visual_origin: LayoutRect,
    slots: Vec<(ViewId, LayoutRect)>,
    layout: crate::layout::LayoutKind,
    reorder_ratio: sweets_config::ReorderRatio,
    intent: Option<MoveDropIntent>,
}

#[derive(Clone, Copy)]
pub(crate) enum TiledMoveAnchor {
    Preserve,
    CenterAt((f64, f64)),
}

pub(crate) struct TiledMoveFinish {
    pub(crate) workspace_changed: bool,
    pub(crate) released_outer: LayoutRect,
}

impl TiledMove {
    pub(crate) fn view_id(&self) -> ViewId {
        self.view_id
    }
}

impl DesktopState {
    pub(crate) fn move_overlay(&self) -> Option<ViewId> {
        self.move_overlay.map(|overlay| overlay.view_id)
    }

    /// the view a pointer move grab is actually dragging, which is the view
    /// whose appearance resolves through its dragged state
    pub(crate) fn dragged_view(&self) -> Option<ViewId> {
        self.move_overlay
            .filter(|overlay| overlay.moved)
            .map(|overlay| overlay.view_id)
    }

    pub(crate) fn begin_move_overlay(&mut self, id: ViewId) -> bool {
        if !self.is_focusable(id) || self.move_overlay.is_some() {
            return false;
        }
        self.move_overlay = Some(MoveOverlay {
            view_id: id,
            moved: false,
        });
        true
    }

    /// records that this grab has travelled, which is what admits its dragged
    /// appearance. Reports whether that was the grab's first motion
    pub(crate) fn mark_move_overlay_moved(&mut self, id: ViewId) -> bool {
        let Some(overlay) = self
            .move_overlay
            .as_mut()
            .filter(|overlay| overlay.view_id == id && !overlay.moved)
        else {
            return false;
        };
        overlay.moved = true;
        true
    }

    pub(crate) fn clear_move_overlay(&mut self, id: ViewId) -> bool {
        if self.move_overlay() != Some(id) {
            return false;
        }
        self.move_overlay = None;
        true
    }

    /// whether lifting this tiled view would expose a source slot while other
    /// tiled views wait for their client-ready reflow.
    pub(crate) fn tiled_move_needs_vacated_cover(&self, id: ViewId) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        if view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return false;
        }
        let workspace = view.workspace;
        self.tiled_projection(workspace)
            .views()
            .any(|candidate| candidate != id)
    }

    #[cfg(test)]
    pub(crate) fn begin_tiled_move(
        &mut self,
        id: ViewId,
        anchor: TiledMoveAnchor,
    ) -> Option<TiledMove> {
        let visual_origin = self.target(id)?;
        self.begin_tiled_move_from_presentation(id, anchor, visual_origin)
    }

    pub(crate) fn begin_tiled_move_from_presentation(
        &mut self,
        id: ViewId,
        anchor: TiledMoveAnchor,
        visual_origin: LayoutRect,
    ) -> Option<TiledMove> {
        if self.tiled_move_visual.is_some() || self.move_overlay().is_some() {
            return None;
        }
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return None;
        }

        let workspace = view.workspace;
        if visual_origin.size.0 <= 0 || visual_origin.size.1 <= 0 {
            return None;
        }
        let visual_origin = match anchor {
            TiledMoveAnchor::Preserve => visual_origin,
            TiledMoveAnchor::CenterAt(point) => centered_target(visual_origin, point),
        };
        let members = if self.view(id).and_then(|view| view.group).is_some() {
            self.group_members(id)
        } else {
            vec![id]
        };
        let workspace_record = self.workspace(workspace)?;
        let layout = workspace_record.layout;
        let slots = self
            .tiled_projection(workspace)
            .views()
            .filter_map(|candidate| self.target(candidate).map(|target| (candidate, target)))
            .collect();
        self.focus(id);
        let grab = TiledMove {
            view_id: id,
            workspace,
            members,
            visual_origin,
            slots,
            layout,
            reorder_ratio: self.reorder_ratio,
            intent: None,
        };
        self.tiled_move_visual = Some(TiledMoveVisual {
            view_id: id,
            target: visual_origin,
            group: self.view(id).and_then(|view| view.group),
        });
        if !self.begin_move_overlay(id) {
            self.tiled_move_visual = None;
            return None;
        }
        self.retile_workspace(workspace);
        Some(grab)
    }

    pub(crate) fn update_tiled_move(&mut self, grab: &TiledMove, delta: (i32, i32)) -> bool {
        if !self.tiled_move_is_active(grab.view_id) {
            return false;
        }
        let Some(_view) = self.views.iter().find(|view| {
            view.id == grab.view_id
                && view.workspace == grab.workspace
                && view.lifecycle == ViewLifecycle::Mapped
                && view.mode == ViewMode::Tiled
                && view.presentation == ViewPresentation::Normal
                && !view.minimized
        }) else {
            return false;
        };
        let target = LayoutRect::new(
            (
                grab.visual_origin.location.0.saturating_add(delta.0),
                grab.visual_origin.location.1.saturating_add(delta.1),
            ),
            grab.visual_origin.size,
        );
        let Some(visual) = self
            .tiled_move_visual
            .as_mut()
            .filter(|visual| visual.view_id == grab.view_id)
        else {
            return false;
        };
        if visual.target == target {
            return false;
        }
        visual.target = target;
        true
    }

    pub(crate) fn cancel_tiled_move(&mut self, grab: &TiledMove) {
        if self.clear_tiled_move_visual(grab.view_id) {
            self.clear_move_overlay(grab.view_id);
            self.retile_workspace(grab.workspace);
        }
    }

    pub(super) fn clear_tiled_move_visual(&mut self, id: ViewId) -> bool {
        if !self.tiled_move_is_active(id) {
            return false;
        }
        self.tiled_move_visual = None;
        true
    }

    pub(super) fn participates_in_tiled_layout(&self, id: ViewId) -> bool {
        self.participates_in_layout(id)
            && self
                .tiled_move_visual
                .is_none_or(|visual| !self.lifted_member(id, visual))
    }

    pub(super) fn lifted_member(&self, id: ViewId, visual: TiledMoveVisual) -> bool {
        id == visual.view_id
            || visual
                .group
                .is_some_and(|group| self.view(id).is_some_and(|view| view.group == Some(group)))
    }

    fn tiled_move_is_active(&self, id: ViewId) -> bool {
        self.tiled_move_visual
            .is_some_and(|visual| visual.view_id == id)
    }
}

fn centered_target(target: LayoutRect, point: (f64, f64)) -> LayoutRect {
    let centered_axis =
        |coordinate: f64, length: i32| (coordinate - f64::from(length) / 2.0).round() as i32;
    LayoutRect::new(
        (
            centered_axis(point.0, target.size.0),
            centered_axis(point.1, target.size.1),
        ),
        target.size,
    )
}

#[cfg(test)]
mod tests;
