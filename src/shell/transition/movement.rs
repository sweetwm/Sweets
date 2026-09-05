use std::time::Duration;

use smithay::utils::{Logical, Point, Rectangle};

use crate::{
    animation::{AnimationFrameSample, TransitionGeneration, interpolate_i32},
    desktop::ViewId,
    layout::LayoutRect,
};

use super::motion::{GeometryMotion, MotionAccept, MotionCore};

use crate::shell::{ShellState, hit_test::SceneDamage};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct MoveGeometry {
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
}

impl MoveGeometry {
    pub(in crate::shell) fn translated(self, offset: Point<i32, Logical>) -> Self {
        Self {
            outer: translated(self.outer, offset),
            content: translated(self.content, offset),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingMoveSample {
    frame: AnimationFrameSample,
    geometry: MoveGeometry,
    endpoint: bool,
}

pub(in crate::shell) struct WindowMovement {
    core: MotionCore,
    source: MoveGeometry,
    target: MoveGeometry,
    accepted: MoveGeometry,
    pending: Option<PendingMoveSample>,
}

impl WindowMovement {
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        output_name: String,
        source: MoveGeometry,
        target: MoveGeometry,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            core: MotionCore::new(generation, output_name, spec),
            source,
            target,
            accepted: source,
            pending: None,
        }
    }

    /// Carries both ends of this movement by `offset` without touching its
    /// clock.
    ///
    /// A movement normally travels to a slot that stands still. A
    /// drag-centering residual travels to wherever the pointer currently holds
    /// the window, and the pointer keeps moving it. Translating source, target
    /// and every sample by the same offset leaves the interpolation - and so
    /// the residual still owed - exactly as it was, while keeping every
    /// absolute rectangle this movement reports truthful: the captured
    /// presentation, the frozen source of a close, and the rectangle a drop is
    /// released from all read them.
    pub(in crate::shell) fn translate(&mut self, offset: Point<i32, Logical>) {
        self.source = self.source.translated(offset);
        self.target = self.target.translated(offset);
        self.accepted = self.accepted.translated(offset);
        if let Some(pending) = self.pending.as_mut() {
            pending.geometry = pending.geometry.translated(offset);
        }
    }

    pub(in crate::shell) fn with_outputs(mut self, outputs: super::motion::MotionOutputs) -> Self {
        self.core.set_outputs(outputs);
        self
    }

    pub(in crate::shell) const fn exclusive_output(&self) -> bool {
        self.core.exclusive_output()
    }

    pub(in crate::shell) fn outputs(&self) -> &super::motion::MotionOutputs {
        self.core.outputs()
    }

    pub(in crate::shell) fn update_pacing_output(
        &mut self,
        source_area: i64,
        destination_area: i64,
    ) {
        self.core
            .update_pacing_output(source_area, destination_area);
    }

    pub(in crate::shell) fn paced_by(&self, output_name: &str) -> bool {
        self.core.paced_by(output_name)
    }

    pub(in crate::shell) const fn coordinate_relayout(&mut self) {
        self.core.coordinate_relayout();
    }

    pub(in crate::shell) const fn is_coordinated_relayout(&self) -> bool {
        self.core.is_coordinated_relayout()
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some((progress, endpoint)) = self.core.begin_sample(sampled_at) else {
            return false;
        };
        let geometry = if self.core.is_source_phase() {
            self.source
        } else {
            interpolate_geometry(self.source, self.target, progress).unwrap_or(self.target)
        };
        self.pending = Some(PendingMoveSample {
            frame: self.core.frame(sampled_at),
            geometry,
            endpoint,
        });
        true
    }

    /// Returns true once the exact destination frame has been accepted
    pub(in crate::shell) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let accepted_geometry = pending.geometry;
        match self.core.accept_frame(pending.frame, pending.endpoint) {
            MotionAccept::Rejected => false,
            MotionAccept::Running => {
                self.accepted = accepted_geometry;
                false
            }
            MotionAccept::Endpoint => {
                self.accepted = self.target;
                true
            }
        }
    }

    pub(in crate::shell) const fn has_pending_sample(&self) -> bool {
        self.pending.is_some()
    }

    fn accepted_geometry(&self) -> MoveGeometry {
        self.accepted
    }

    /// Gives this movement back to its own clock; see
    /// [`super::motion::MotionCore::resume`].
    pub(in crate::shell) fn resume(&mut self) -> bool {
        self.core.resume()
    }

    /// Where the renderer last drew this view, which a slide moves away from
    /// its slot for the whole of its travel.
    /// The endpoint this movement is travelling to, which it settles at
    pub(in crate::shell) const fn target_presentation(&self) -> (LayoutRect, LayoutRect) {
        (self.target.outer, self.target.content)
    }

    pub(in crate::shell) const fn accepted_presentation(&self) -> (LayoutRect, LayoutRect) {
        (self.accepted.outer, self.accepted.content)
    }

    fn scene_geometry(&self) -> MoveGeometry {
        self.pending.map_or(self.accepted, |sample| sample.geometry)
    }

    pub(in crate::shell) fn scene_is_endpoint(&self) -> bool {
        self.pending.is_some_and(|sample| sample.endpoint)
    }

    pub(in crate::shell) const fn is_source_phase(&self) -> bool {
        self.core.is_source_phase()
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.core.generation()
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        self.core.output_name()
    }

    /// The output this is currently presented on; see
    /// [`super::motion::MotionCore::pacing_output`].
    pub(in crate::shell) fn pacing_output(&self) -> &str {
        self.core.pacing_output()
    }

    /// True while this movement is drawn on `output_name`; see
    /// [`super::motion::MotionOutputs::draw_on`].
    pub(in crate::shell) fn draws_on(&self, output_name: &str) -> bool {
        self.core
            .outputs()
            .draw_on(self.core.output_name(), output_name)
    }

    fn damage(&self, special: bool) -> Option<SceneDamage> {
        let pending = self.pending?;
        // Moving renderer elements already contribute exact old/new damage. This
        // swept region additionally covers transparent client pixels and the
        // largest retained blur support radius
        let geometry = union(
            self.accepted.outer,
            pending.geometry.outer,
            crate::rendering::MAX_EXPANDED_RADIUS,
        );
        Some(SceneDamage {
            id: self.core.damage_id().clone(),
            commit: self.core.damage_commit(),
            geometry,
            output_name: self.core.output_name().to_owned(),
            exclusive_output: self.core.exclusive_output(),
            special,
        })
    }
}

impl ShellState {
    pub(crate) fn replace_animations_config(
        &mut self,
        animations: sweets_config::AnimationsConfig,
    ) -> bool {
        if self.animations == animations {
            return false;
        }
        let previous = self.animations;
        let master_disabled = !animations.enabled();
        // One family paces every geometry motion, so a change to it settles the
        // relayout round whichever mechanism that round's members are using
        let settle = master_disabled || previous.window_move() != animations.window_move();
        self.animations = animations;
        let settle_open = master_disabled || previous.window_open() != animations.window_open();
        let open_changed = settle_open && self.settle_window_open_fades();
        let settle_close = master_disabled || previous.window_close() != animations.window_close();
        let close_changed = settle_close && self.disable_window_close_fades();
        let settle_minimize =
            master_disabled || previous.window_minimize() != animations.window_minimize();
        let minimize_changed = settle_minimize && self.settle_window_minimize_fades();
        let settle_special =
            master_disabled || previous.special_workspace() != animations.special_workspace();
        let special_changed = settle_special && self.settle_special_workspace_transition();
        let settle_workspace =
            master_disabled || previous.workspace_switch() != animations.workspace_switch();
        let workspace_changed = settle_workspace && self.settle_numbered_workspace_transitions();
        if settle {
            self.settle_window_relayout()
                || open_changed
                || close_changed
                || minimize_changed
                || special_changed
                || workspace_changed
        } else {
            open_changed
                || close_changed
                || minimize_changed
                || special_changed
                || workspace_changed
        }
    }

    pub(crate) fn prepare_window_move_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let mut prepared = false;
        for view in &mut self.views {
            if let Some(motion) = view
                .motion
                .as_mut()
                .filter(|motion| !motion.is_coordinated_relayout())
                && let Some(movement) = motion.as_move_mut()
                && movement.paced_by(output_name)
            {
                prepared |= movement.prepare(sampled_at);
            }
        }
        prepared
    }

    /// Accepts one frozen output sample and returns whether cleanup or progress needs a frame
    pub(crate) fn accept_window_move_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.views.iter().any(|view| {
            view.motion
                .as_ref()
                .filter(|motion| !motion.is_coordinated_relayout())
                .and_then(GeometryMotion::as_move)
                .is_some_and(|movement| {
                    movement.draws_on(output_name) && movement.pending.is_some()
                })
        });
        let completed = self
            .views
            .iter_mut()
            .filter_map(|view| {
                let movement = view
                    .motion
                    .as_mut()
                    .filter(|motion| !motion.is_coordinated_relayout())?
                    .as_move_mut()?;
                (movement.draws_on(output_name) && movement.accept()).then_some(view.id())
            })
            .collect::<Vec<_>>();
        for id in completed {
            if let Some(view) = self.views.iter_mut().find(|view| view.id() == id) {
                view.motion = None;
            }
        }
        self.prune_relayout_batch();
        accepted
    }

    pub(crate) fn window_move_paces_output(&self, output_name: &str) -> bool {
        self.views.iter().any(|view| {
            view.motion
                .as_ref()
                .and_then(GeometryMotion::as_move)
                // A held movement prepares no sample, so pacing an output for
                // one asks for frames that can never advance it. The resize
                // side already excluded them; movements could not be held at
                // all until they were made symmetric with it.
                .is_some_and(|movement| movement.draws_on(output_name) && !movement.core.is_held())
        })
    }

    pub(crate) fn window_move_blocks_scanout(&self, output_name: &str) -> bool {
        self.window_move_paces_output(output_name)
    }

    /// Freezes every movement at its accepted sample for the round a capture is
    /// about to install, exactly as `hold_window_resizes` does for the other
    /// kind.
    ///
    /// This used to settle them instead. A capture runs before the action is
    /// known to change anything, so an action the desktop rejects - a
    /// directional move already at the edge of its layout is the ordinary one -
    /// destroyed every running movement and snapped its window to the target,
    /// while a resize in the same position was held and resumed. That is the
    /// drift `MotionCore` exists to prevent, and it was the reported "the
    /// animation is much more likely to be cancelled at the edge".
    ///
    /// A round that follows replaces these motions anyway; when none follows,
    /// `resume_ownerless_motions` gives them back their own clock.
    pub(crate) fn hold_window_movements(&mut self) -> bool {
        let dragged = self.motion_owned_by_pointer_grab();
        let mut changed = false;
        for view in &mut self.views {
            if Some(view.id()) != dragged
                && let Some(movement) = view.motion.as_mut().and_then(GeometryMotion::as_move_mut)
            {
                movement.pending = None;
                movement.core.hold();
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn settle_window_movements(&mut self) -> bool {
        // Only movements settle here; a resize motion on another view keeps
        // running, exactly as it did when the two lived in separate fields.
        // A window a pointer grab is dragging keeps its own, for the reason
        // `ShellState::motion_owned_by_pointer_grab` states.
        let dragged = self.motion_owned_by_pointer_grab();
        let endpoints = self
            .views
            .iter()
            .filter(|view| Some(view.id()) != dragged)
            .filter_map(|view| {
                let motion = view.motion.as_ref()?;
                motion.as_move()?;
                Some((view.id(), motion.target_presentation()))
            })
            .collect::<Vec<_>>();
        let mut changed = false;
        for view in &mut self.views {
            if Some(view.id()) != dragged
                && view
                    .motion
                    .as_ref()
                    .is_some_and(|motion| motion.as_move().is_some())
            {
                view.motion = None;
                changed = true;
            }
        }
        for (id, (outer, content)) in endpoints {
            self.record_motion_endpoint(id, outer, content);
        }
        self.prune_relayout_batch();
        changed
    }

    pub(in crate::shell) fn movement_accepted_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str, bool)> {
        let movement = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .motion
            .as_ref()?
            .as_move()?;
        let geometry = movement.accepted_geometry();
        Some((
            geometry.outer,
            geometry.content,
            movement.pacing_output(),
            movement.exclusive_output(),
        ))
    }

    /// How far this view is drawn from `presented`, which is where the caller
    /// would otherwise place it.
    ///
    /// Measured against the presented rectangle rather than the movement's own
    /// target, so the result is the movement's absolute sample whatever the
    /// presented sample happens to say. Both agree while a round owns the view,
    /// because its handoff installed the target as the hold; they differ for
    /// the frames between a capture - which rewrites the hold to the accepted
    /// sample - and the round that replaces the motion. Measuring from the
    /// target there would apply the remaining travel a second time, which is
    /// why movements used to be settled by a capture where resizes were held.
    pub(in crate::shell) fn movement_offset(
        &self,
        id: ViewId,
        presented: LayoutRect,
        scene: bool,
    ) -> Point<i32, Logical> {
        let Some(movement) = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.motion.as_ref().and_then(GeometryMotion::as_move))
        else {
            return Point::from((0, 0));
        };
        let geometry = if scene {
            movement.scene_geometry()
        } else {
            movement.accepted_geometry()
        };
        Point::from((
            geometry
                .outer
                .location
                .0
                .saturating_sub(presented.location.0),
            geometry
                .outer
                .location
                .1
                .saturating_sub(presented.location.1),
        ))
    }

    pub(in crate::shell) fn movement_damage(&self, id: ViewId) -> Option<SceneDamage> {
        let view = self.views.iter().find(|view| view.id() == id)?;
        view.motion
            .as_ref()?
            .as_move()?
            .damage(self.presented_is_special(id))
    }
}

fn interpolate_geometry(
    source: MoveGeometry,
    target: MoveGeometry,
    progress: f64,
) -> Result<MoveGeometry, crate::animation::GeometryError> {
    let x = interpolate_i32(source.outer.location.0, target.outer.location.0, progress)?;
    let y = interpolate_i32(source.outer.location.1, target.outer.location.1, progress)?;
    let offset = Point::from((
        x.saturating_sub(source.outer.location.0),
        y.saturating_sub(source.outer.location.1),
    ));
    Ok(source.translated(offset))
}

fn translated(rect: LayoutRect, offset: Point<i32, Logical>) -> LayoutRect {
    LayoutRect::new(
        (
            rect.location.0.saturating_add(offset.x),
            rect.location.1.saturating_add(offset.y),
        ),
        rect.size,
    )
}

fn union(first: LayoutRect, second: LayoutRect, expansion: i32) -> Rectangle<i32, Logical> {
    let left = first
        .location
        .0
        .min(second.location.0)
        .saturating_sub(expansion);
    let top = first
        .location
        .1
        .min(second.location.1)
        .saturating_sub(expansion);
    let right = first
        .location
        .0
        .saturating_add(first.size.0)
        .max(second.location.0.saturating_add(second.size.0))
        .saturating_add(expansion);
    let bottom = first
        .location
        .1
        .saturating_add(first.size.1)
        .max(second.location.1.saturating_add(second.size.1))
        .saturating_add(expansion);
    Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{MoveGeometry, WindowMovement};
    use crate::{animation::TransitionGeneration, layout::LayoutRect};

    fn spec() -> sweets_config::AnimationSpec {
        let source = b"sweets.animations({ enabled = true, window_move = { duration = 100, curve = { 0, 0, 1, 1 } } })";
        sweets_config::load_source(std::path::Path::new("/test/move.lua"), source)
            .expect("valid animation config")
            .animations()
            .window_move()
    }

    #[test]
    fn first_accepted_sample_is_exact_source_then_progresses_to_exact_target() {
        let source = MoveGeometry {
            outer: LayoutRect::new((0, 10), (100, 80)),
            content: LayoutRect::new((2, 12), (96, 76)),
        };
        let target = MoveGeometry {
            outer: LayoutRect::new((200, 110), (100, 80)),
            content: LayoutRect::new((202, 112), (96, 76)),
        };
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            spec(),
        );
        movement.prepare(Duration::from_millis(20));
        assert_eq!(movement.scene_geometry(), source);
        assert!(!movement.accept());

        movement.prepare(Duration::from_millis(70));
        assert_eq!(movement.scene_geometry().outer.location, (100, 60));
        assert!(!movement.accept());

        movement.prepare(Duration::from_millis(120));
        assert_eq!(movement.scene_geometry(), target);
        assert!(movement.accept());
    }

    #[test]
    fn damage_covers_prior_and_proposed_geometry_with_effect_margin() {
        let source = MoveGeometry {
            outer: LayoutRect::new((200, 200), (100, 80)),
            content: LayoutRect::new((202, 202), (96, 76)),
        };
        let target = MoveGeometry {
            outer: LayoutRect::new((500, 200), (100, 80)),
            content: LayoutRect::new((502, 202), (96, 76)),
        };
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            spec(),
        );
        movement.prepare(Duration::ZERO);
        movement.accept();
        movement.prepare(Duration::from_millis(50));
        let damage = movement.damage(false).expect("prepared movement damage");
        assert_eq!(damage.geometry.loc, (50, 50).into());
        assert_eq!(damage.geometry.size, (550, 380).into());
        // An ordinary layout movement is display-owned by the output pacing it.
        assert!(damage.exclusive_output);

        // A drag residual is not: nothing confines direct manipulation, so its
        // damage reaches every output the drag crosses.
        let mut unconfined = WindowMovement::new(
            TransitionGeneration::FIRST,
            "destination".to_owned(),
            source,
            target,
            spec(),
        )
        .with_outputs(super::super::motion::MotionOutputs::Unconfined);
        unconfined.prepare(Duration::ZERO);
        assert!(
            !unconfined
                .damage(false)
                .expect("prepared unconfined movement damage")
                .exclusive_output
        );
    }

    /// A drag-centering residual travels toward a destination the pointer keeps
    /// moving, so both ends are carried with it. What must survive that is the
    /// residual still owed - the interpolation - and the absolute rectangle the
    /// movement reports, which is what a release drops from and what a capture
    /// and a close freeze record. Losing the second one puts the dropped window
    /// back at the anchored rectangle in a single frame.
    #[test]
    fn retargeting_a_movement_keeps_its_residual_and_follows_its_destination() {
        let target = MoveGeometry {
            outer: LayoutRect::new((400, 300), (100, 80)),
            content: LayoutRect::new((402, 302), (96, 76)),
        };
        let source = target.translated((-200, -120).into());
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            target,
            spec(),
        );
        movement.prepare(Duration::ZERO);
        movement.accept();
        movement.prepare(Duration::from_millis(40));
        movement.accept();

        let owed = |movement: &WindowMovement| {
            let accepted = movement.accepted_geometry().outer.location;
            let target = movement.target.outer.location;
            (accepted.0 - target.0, accepted.1 - target.1)
        };
        let before = owed(&movement);
        assert_ne!(before, (0, 0), "the residual should still be in flight");
        let drawn = movement.accepted_geometry();

        let delta = (37, -21);
        movement.translate(delta.into());

        assert_eq!(owed(&movement), before);
        assert_eq!(
            movement.accepted_geometry(),
            drawn.translated(delta.into()),
            "the rectangle a release drops from follows the pointer"
        );

        movement.prepare(Duration::from_millis(120));
        assert!(movement.accept());
        assert_eq!(
            movement.accepted_geometry(),
            target.translated(delta.into())
        );
    }

    #[test]
    fn interruption_uses_the_last_accepted_geometry_as_its_exact_first_frame() {
        let source = MoveGeometry {
            outer: LayoutRect::new((0, 0), (100, 80)),
            content: LayoutRect::new((2, 2), (96, 76)),
        };
        let first_target = source.translated((200, 0).into());
        let mut first = WindowMovement::new(
            TransitionGeneration::FIRST,
            "test".to_owned(),
            source,
            first_target,
            spec(),
        );
        first.prepare(Duration::ZERO);
        first.accept();
        first.prepare(Duration::from_millis(40));
        first.accept();
        let accepted = first.accepted_geometry();

        let reverse_target = source.translated((-100, 0).into());
        let mut interrupted = WindowMovement::new(
            TransitionGeneration::FIRST.next(),
            "test".to_owned(),
            accepted,
            reverse_target,
            spec(),
        );
        interrupted.prepare(Duration::from_millis(41));

        assert_eq!(interrupted.scene_geometry(), accepted);
        assert_eq!(interrupted.accepted_geometry(), accepted);
    }

    /// A crossing view has one shared geometry even when its two outputs run at
    /// different refresh rates. The clock follows the output containing most
    /// of the view, and a target prediction older than the last source sample
    /// is ignored rather than making the window step backwards.
    #[test]
    fn mixed_refresh_clock_handoff_keeps_crossing_geometry_monotonic() {
        let source = MoveGeometry {
            outer: LayoutRect::new((0, 0), (100, 80)),
            content: LayoutRect::new((2, 2), (96, 76)),
        };
        let target = source.translated((200, 0).into());
        let mut movement = WindowMovement::new(
            TransitionGeneration::FIRST,
            "60hz".to_owned(),
            source,
            target,
            spec(),
        )
        .with_outputs(super::super::motion::MotionOutputs::Crossing(
            "144hz".to_owned(),
        ));

        assert!(movement.paced_by("60hz"));
        assert!(movement.prepare(Duration::from_millis(16)));
        assert!(!movement.accept());
        assert!(movement.prepare(Duration::from_millis(49)));
        assert!(!movement.accept());
        let before_handoff = movement.accepted_geometry().outer.location.0;

        movement.update_pacing_output(40, 60);
        assert!(movement.paced_by("144hz"));
        assert!(!movement.paced_by("60hz"));
        assert!(!movement.prepare(Duration::from_millis(45)));
        assert!(movement.prepare(Duration::from_millis(52)));
        assert!(movement.scene_geometry().outer.location.0 >= before_handoff);
    }
}
