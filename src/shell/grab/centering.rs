//! The drag-centering residual.
//!
//! `drag_center_cursor` puts a tiled window's centre under the pointer the
//! moment a compositor move grab starts, which without this moves it there in
//! a single frame. What the user should see is the window travelling from the
//! slot it was tiled in to where the pointer now holds it.
//!
//! It is a residual rather than a transition, for the same reason an
//! interrupted opening hands one to the round that supersedes it: a pointer
//! grab publishes every intermediate target it is asked for, so the
//! authoritative rectangle has to stay exactly where the pointer puts it. The
//! residual is only the decaying difference between that rectangle and the one
//! the renderer draws, and nothing that reads the authoritative rectangle -
//! motion, drop, reorder, output crossing - is delayed or deflected by how
//! much of it is left.
//!
//! It is one ordinary [`WindowMovement`] on the dragged view, so it inherits
//! that machine's clock, frame pacing, damage, scanout policy and the
//! `window_move` timing rather than growing a family of its own. Its one
//! unusual property is that its destination moves, which
//! [`WindowMovement::translate`] carries.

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
    /// The view whose geometry motion belongs to a pointer grab rather than to
    /// cosmetic presentation, if one is being dragged.
    ///
    /// Three places read this, and all three are about a cosmetic round owning
    /// neither the motion nor the window. A capture encodes every accepted
    /// motion position into the presented scene and then settles the motions,
    /// so their offsets cannot be applied to it a second time - but
    /// `presented_target` returns this window's live pointer target rather
    /// than that scene, so nothing of its motion is double-applied. A relayout
    /// clears the slot of every view it could admit and then installs exactly
    /// its members, so it must skip this one. And it must not admit this one
    /// either: a dragged window's target is wherever the pointer holds it, so
    /// it differs from the presented scene on every motion event and qualifies
    /// as a candidate on every round the drag stages. Admitting it hands one
    /// window two sources - the live pointer rectangle and a stale
    /// interpolation - which disagree by however far the pointer has travelled
    /// since that round captured. Its residual ends with the grab.
    pub(in crate::shell) fn motion_owned_by_pointer_grab(&self) -> Option<ViewId> {
        self.desktop.move_overlay()
    }

    /// Takes the dragged view's motion slot as a compositor move grab begins.
    ///
    /// `presented_outer` is the rectangle the renderer last drew this window
    /// at, captured before the grab moved it. Whatever cosmetic motion the
    /// view owned is replaced rather than layered: direct manipulation wins
    /// immediately over cosmetic presentation, and that motion had reached
    /// exactly `presented_outer`, so the grab simply draws on from there.
    pub(super) fn begin_drag_centering(&mut self, view_id: ViewId, presented_outer: LayoutRect) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
            view.motion = None;
        }
        // The view leaves whichever cosmetic batch owned it; it is direct
        // manipulation now.
        self.prune_relayout_batch();
        let Some(movement) = self.drag_centering_movement(view_id, presented_outer) else {
            return;
        };
        if let Some(view) = self.views.iter_mut().find(|view| view.id() == view_id) {
            view.motion = Some(GeometryMotion::Move(movement));
        }
    }

    /// Carries the residual with the pointer.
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

    /// Ends the residual with the grab and reports where the renderer last
    /// drew the dragged window.
    ///
    /// A release lets go of what is on screen, which is the authoritative
    /// rectangle plus whatever residual is left. The caller captures that same
    /// rectangle as the presented one, so leaving the movement in place would
    /// apply the residual to it a second time.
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
        // A drag is direct manipulation and nothing confines it, so the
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
