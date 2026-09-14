//! the drag-centering residual.

use smithay::utils::{Logical, Point};

use crate::{desktop::ViewId, layout::LayoutRect};

use super::super::{
    ShellState,
    transition::{
        motion::GeometryMotion,
        movement::{MoveGeometry, WindowMovement},
    },
};

impl ShellState {
    /// the view whose geometry motion belongs to a pointer grab rather than to cosmetic
    /// presentation, if one is being dragged.
    pub(in crate::shell) fn motion_owned_by_pointer_grab(&self) -> Option<ViewId> {
        self.desktop.move_overlay()
    }

    /// takes the dragged view's motion slot as a compositor move grab begins.
    pub(super) fn begin_drag_centering(&mut self, view_id: ViewId, presented_outer: LayoutRect) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
            view.motion = None;
        }
        // the view leaves whichever cosmetic batch owned it; it is direct
        // manipulation now.
        self.prune_relayout_batch();
        let Some(movement) = self.drag_centering_movement(view_id, presented_outer) else {
            return;
        };
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
            view.motion = Some(GeometryMotion::Move(movement));
        }
    }

    /// carries the residual with the pointer.
    ///
    /// `previous_outer` is the authoritative rectangle from before this motion
    /// event; the difference to the current one is what the pointer just moved
    /// the window by, and the residual owes the same distance from wherever it
    /// has reached.
    pub(super) fn follow_drag_centering(
        &mut self,
        view_id: ViewId,
        previous_outer: Option<LayoutRect>,
    ) {
        let Some(offset) = previous_outer
            .zip(self.desktop.target(view_id))
            .map(|(previous, current)| translation(previous, current))
            .filter(|offset| *offset != Point::from((0, 0)))
        else {
            return;
        };
        if let Some(movement) = self
            .views
            .iter_mut()
            .find(|view| view.id() == view_id)
            .and_then(|view| view.motion.as_mut())
            .and_then(GeometryMotion::as_move_mut)
        {
            movement.translate(offset);
        }
    }

    /// ends the residual with the grab and reports where the renderer last drew the dragged window.
    pub(super) fn end_drag_centering(&mut self, view_id: ViewId) -> Option<LayoutRect> {
        let drawn = self
            .movement_accepted_target(view_id)
            .map(|(outer, ..)| outer);
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
            view.motion = None;
        }
        self.prune_relayout_batch();
        drawn
    }

    fn drag_centering_movement(
        &mut self,
        view_id: ViewId,
        presented_outer: LayoutRect,
    ) -> Option<WindowMovement> {
        let spec = self.animations.window_move();
        if !self.animations.enabled() || !spec.enabled() || spec.duration().is_zero() {
            return None;
        }
        let target = MoveGeometry {
            outer: self.desktop.target(view_id)?,
            content: self.desktop.content_target(view_id)?,
        };
        let offset = translation(target.outer, presented_outer);
        if offset == Point::from((0, 0)) {
            return None;
        }
        let output_name = self.desktop.output_name_for_view(view_id)?.to_owned();
        let generation = self.next_generation();
        // a drag is direct manipulation and nothing confines it, so the
        // residual is drawn on every output it crosses rather than clipped to
        // the one it started on. It names no destination output because it has
        // none: the pointer decides where it ends.
        Some(
            WindowMovement::new(
                generation,
                output_name,
                target.translated(offset),
                target,
                spec,
            )
            .with_outputs(crate::shell::transition::motion::MotionOutputs::Unconfined),
        )
    }
}

fn translation(from: LayoutRect, to: LayoutRect) -> Point<i32, Logical> {
    Point::from((
        to.location.0.saturating_sub(from.location.0),
        to.location.1.saturating_sub(from.location.1),
    ))
}
