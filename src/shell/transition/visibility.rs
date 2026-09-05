//! Whole-object visibility transition.
//!
//! Opening, closing, vacated-slot cover, minimize, and restore all animate the
//! same thing: one presentation moving between fully present and fully hidden.
//! They differ only in direction, in where they start, and in the policy that
//! owns them, so the state machine lives here and the owning modules keep their
//! own admission, barrier, and retirement rules.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
    desktop::ViewId,
    layout::{LayoutRect, SlideTie},
};

use crate::shell::hit_test::SceneDamage;

/// Which endpoint the transition is travelling towards. Visibility is always
/// expressed as 1.0 present and 0.0 hidden, so both directions share one
/// timeline space and one set of whole-object transforms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum VisibilityDirection {
    /// Closing, vacating, or minimizing: present towards hidden.
    Out,
    /// Restoring a minimized window: hidden towards present.
    In,
}

impl VisibilityDirection {
    const fn endpoint(self) -> f64 {
        match self {
            Self::Out => 0.0,
            Self::In => 1.0,
        }
    }
}

/// How a slide's direction resolved, which is what an admission log has to
/// name: the resolved direction cannot say whether it was written down or
/// derived, and a report is usually about an object entering from an edge
/// nobody named
///
/// The derivation's own word differs by family - a layer surface answers from
/// its anchor, a window from its slot - so the caller supplies it rather than
/// the enum guessing
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum SlideResolution {
    /// The origin named a direction outright, so nothing was consulted
    Fixed,
    /// `auto`, and the object's own position answered
    Derived,
    /// `auto`, and nothing could be derived, so the default axis was used
    Fallback,
}

impl SlideResolution {
    pub(in crate::shell) const fn name(self, derived: &'static str) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Derived => derived,
            Self::Fallback => "default",
        }
    }

    const fn of(origin: sweets_config::SlideOrigin, derived: bool) -> Self {
        match origin {
            sweets_config::SlideOrigin::Fixed(_) => Self::Fixed,
            sweets_config::SlideOrigin::Auto if derived => Self::Derived,
            sweets_config::SlideOrigin::Auto => Self::Fallback,
        }
    }
}

/// One configured visual beside the direction and distance its slide resolved
///
/// The spec keeps the *policies* the user wrote, which stay `auto` forever;
/// these are those policies answered once against where the object actually is.
/// They are separate because a resolved value is not a configurable one: a
/// derived direction has no written spelling, and a measured distance may
/// legitimately exceed what a configuration is allowed to name - an ultrawide's
/// horizontal clearance passes the written cap
#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct ResolvedVisibility {
    spec: sweets_config::WindowAnimationSpec,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    resolution: SlideResolution,
}

impl ResolvedVisibility {
    pub(in crate::shell) const fn new(
        spec: sweets_config::WindowAnimationSpec,
        direction: sweets_config::WindowAnimationDirection,
        distance: sweets_config::WindowAnimationDistance,
    ) -> Self {
        Self {
            spec,
            direction,
            distance,
            resolution: SlideResolution::of(spec.origin(), true),
        }
    }

    /// One spec resolved against where the object actually is: its direction
    /// from the work-area edge its slot lies along, then its distance from that
    /// slot to the edge of the output pacing it
    ///
    /// The order matters - the distance is measured along the direction - and
    /// the two rectangles differ on purpose. A slot lies along the *work area*,
    /// which is the frame a layout places it in; it has to clear the *output*,
    /// because a slide travels behind a bar rather than stopping at it.
    ///
    /// `tie` is the stack axis of the layout that placed the slot, which is
    /// what a slot lying along a corner resolves along
    pub(in crate::shell) fn measured(
        spec: sweets_config::WindowAnimationSpec,
        object: LayoutRect,
        work_area: LayoutRect,
        output: LayoutRect,
        tie: SlideTie,
    ) -> Self {
        let mut derived = false;
        let (direction, distance) = spec.resolve(
            || {
                let edge = super::motion::slot_direction(object, work_area, tie);
                derived = edge.is_some();
                edge
            },
            |direction| super::motion::slide_clearing(object, output, direction),
        );
        Self {
            spec,
            direction,
            distance,
            resolution: SlideResolution::of(spec.origin(), derived),
        }
    }

    pub(in crate::shell) const fn spec(self) -> sweets_config::WindowAnimationSpec {
        self.spec
    }

    pub(in crate::shell) const fn direction(self) -> sweets_config::WindowAnimationDirection {
        self.direction
    }

    pub(in crate::shell) const fn distance(self) -> sweets_config::WindowAnimationDistance {
        self.distance
    }

    pub(in crate::shell) const fn resolution(self) -> SlideResolution {
        self.resolution
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingVisibilitySample {
    frame: AnimationFrameSample,
    visibility: f32,
    scale: f64,
    offset: (i32, i32),
    endpoint: bool,
}

#[derive(Clone, Copy, Debug)]
enum VisibilityPhase {
    /// Held at the last accepted sample until its owner releases it.
    Waiting(VisibilityDirection),
    /// Released, presenting the exact source sample the timeline starts from.
    Source(VisibilityDirection),
    Running {
        timeline: Timeline,
        direction: VisibilityDirection,
    },
}

pub(in crate::shell) struct WindowVisibilityFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    /// The spec's direction and distance policies already resolved against
    /// `outer`, its work area and the output pacing this transition. Both are
    /// derivations only the compositor can make, so they are taken once here
    /// rather than at every sample
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    accepted_visibility: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingVisibilitySample>,
    /// When the renderer last accepted a sample. `None` until the first one,
    /// which is also what proves a renderer-owned image exists.
    accepted_at: Option<Duration>,
    phase: VisibilityPhase,
    spec: Option<sweets_config::WindowAnimationSpec>,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct VisibilitySceneSample {
    pub(in crate::shell) generation: TransitionGeneration,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) geometry_outer: LayoutRect,
    pub(in crate::shell) alpha: f32,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) offset: (i32, i32),
    pub(in crate::shell) effect: sweets_config::WindowAnimationType,
}

impl WindowVisibilityFade {
    /// A presentation that is fully present and held until its owner releases
    /// it: a closing window, a vacated slot cover, or a minimizing window.
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<ResolvedVisibility>,
    ) -> Self {
        Self::at(
            generation,
            outer,
            spec,
            1.0,
            VisibilityPhase::Waiting(VisibilityDirection::Out),
        )
    }

    /// A presentation that starts hidden and is already travelling towards
    /// presence: a window opening, or one restoring from fully minimized.
    ///
    /// There is nothing to hold here - no earlier frame of this window was ever
    /// presented - so it begins released, in the hidden pose its spec defines.
    pub(in crate::shell) fn entering(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: ResolvedVisibility,
    ) -> Self {
        Self::travelling(generation, outer, spec, 0.0, VisibilityDirection::In)
    }

    /// A presentation already travelling from a known visibility.
    ///
    /// A group transition that reverses mid-flight resumes this way: its
    /// replacement starts from the sample the user last saw rather than from a
    /// fresh endpoint, which is the same rule [`Self::hold_for`] gives the
    /// transitions that can outlive their reversal.
    pub(in crate::shell) fn travelling(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: ResolvedVisibility,
        from: f32,
        direction: VisibilityDirection,
    ) -> Self {
        Self::at(
            generation,
            outer,
            Some(spec),
            from,
            VisibilityPhase::Source(direction),
        )
    }

    fn at(
        generation: TransitionGeneration,
        outer: LayoutRect,
        resolved: Option<ResolvedVisibility>,
        visibility: f32,
        phase: VisibilityPhase,
    ) -> Self {
        let spec = resolved.map(ResolvedVisibility::spec);
        let direction = resolved.map_or(
            sweets_config::EDGELESS_DIRECTION,
            ResolvedVisibility::direction,
        );
        let distance = resolved.map_or(
            sweets_config::WindowAnimationDistance::resolved(0),
            ResolvedVisibility::distance,
        );
        Self {
            generation,
            outer,
            direction,
            distance,
            accepted_visibility: visibility,
            accepted_scale: visibility_scale(spec, f64::from(visibility)),
            accepted_offset: visibility_offset(spec, direction, distance, f64::from(visibility)),
            pending: None,
            accepted_at: None,
            phase,
            spec,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(in crate::shell) const fn outer(&self) -> LayoutRect {
        self.outer
    }

    pub(in crate::shell) const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(in crate::shell) const fn is_waiting(&self) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(_))
    }

    pub(in crate::shell) fn is_waiting_for(&self, direction: VisibilityDirection) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(waiting) if waiting == direction)
    }

    /// Returns to the held state so a reversal can restart from the sample the
    /// user last saw instead of from a fresh endpoint.
    pub(in crate::shell) fn hold_for(&mut self, direction: VisibilityDirection) {
        self.pending = None;
        self.phase = VisibilityPhase::Waiting(direction);
    }

    /// Releases the held image. Returns false when this transition cannot
    /// animate, so its owner retires the presentation immediately.
    pub(in crate::shell) fn begin(&mut self, direction: VisibilityDirection) -> bool {
        if !self.is_waiting_for(direction)
            || !self
                .spec
                .is_some_and(|spec| spec.enabled() && !spec.duration().is_zero())
        {
            return false;
        }
        self.phase = VisibilityPhase::Source(direction);
        true
    }

    pub(in crate::shell) fn disable(&mut self) {
        self.spec = None;
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (visibility, endpoint) = match self.phase {
            VisibilityPhase::Waiting(_) => return false,
            // The source frame is the exact sample already on screen, so an
            // interrupted transition reverses without a visible jump.
            VisibilityPhase::Source(_) => (self.accepted_visibility, false),
            VisibilityPhase::Running {
                timeline,
                direction,
                ..
            } => (
                timeline
                    .bounded_value(sampled_at)
                    .unwrap_or_else(|_| direction.endpoint()) as f32,
                timeline.is_done(sampled_at),
            ),
        };
        let visibility = visibility.clamp(0.0, 1.0);
        self.damage_commit.increment();
        self.pending = Some(PendingVisibilitySample {
            frame: AnimationFrameSample::new(self.generation, sampled_at),
            visibility,
            scale: visibility_scale(self.spec, f64::from(visibility)),
            offset: visibility_offset(
                self.spec,
                self.direction,
                self.distance,
                f64::from(visibility),
            ),
            endpoint,
        });
        true
    }

    /// Returns true once the travelled endpoint is accepted, which is the
    /// owner's signal to retire the presentation.
    pub(in crate::shell) fn accept(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        if pending.frame.generation() != self.generation {
            return false;
        }
        self.accepted_visibility = pending.visibility;
        self.accepted_scale = pending.scale;
        self.accepted_offset = pending.offset;
        self.accepted_at = Some(pending.frame.sampled_at());
        let direction = match self.phase {
            VisibilityPhase::Waiting(_) => return false,
            VisibilityPhase::Running { direction, .. } if pending.endpoint => {
                self.settle_at(direction);
                return true;
            }
            VisibilityPhase::Running { .. } => return false,
            VisibilityPhase::Source(direction) => direction,
        };
        if !self.start_travel(direction, pending.frame.sampled_at()) {
            // Nothing can carry this transition, so it is already at its
            // endpoint and its owner may retire it.
            self.settle_at(direction);
            return true;
        }
        false
    }

    /// Installs the travel towards `direction`, returning false when no
    /// timeline can carry it.
    fn start_travel(&mut self, direction: VisibilityDirection, start: Duration) -> bool {
        let Some(timeline) = self.timeline(direction, start) else {
            return false;
        };
        self.phase = VisibilityPhase::Running {
            timeline,
            direction,
        };
        true
    }

    /// The timeline for the remaining travel at the configured pace.
    fn timeline(&self, direction: VisibilityDirection, start: Duration) -> Option<Timeline> {
        let source = f64::from(self.accepted_visibility);
        self.spec.and_then(|spec| {
            Timeline::from_config(true, source, direction.endpoint(), start, spec.animation())
                .ok()
                .flatten()
        })
    }

    fn settle_at(&mut self, direction: VisibilityDirection) {
        let endpoint = direction.endpoint();
        self.accepted_visibility = endpoint as f32;
        self.accepted_scale = visibility_scale(self.spec, endpoint);
        self.accepted_offset =
            visibility_offset(self.spec, self.direction, self.distance, endpoint);
    }

    /// The sample to draw: the one in flight, or the last accepted one.
    pub(in crate::shell) fn scene_sample(&self) -> VisibilitySceneSample {
        let (alpha, scale, offset) = self.pending.map_or(
            (
                self.accepted_visibility,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |pending| (pending.visibility, pending.scale, pending.offset),
        );
        self.sample(alpha, scale, offset)
    }

    /// The raw timeline progress, 1.0 present and 0.0 hidden
    ///
    /// This is not what the object is drawn at. A plain slide travels whole, so
    /// its drawn alpha is projected to 1.0 while this keeps advancing - and the
    /// two consumers here need the progress: a reversal resumes from it, and a
    /// companion element that is not part of the travelling object follows it.
    /// Reading the drawn alpha instead pins both to 1.0 for a whole slide
    pub(in crate::shell) fn visibility(&self, scene: bool) -> f32 {
        if scene {
            self.pending
                .map_or(self.accepted_visibility, |pending| pending.visibility)
        } else {
            self.accepted_visibility
        }
    }

    /// The last sample the renderer accepted, which is the only valid source
    /// for an interruption: a sample still in flight was never presented
    pub(in crate::shell) fn accepted_sample(&self) -> VisibilitySceneSample {
        self.sample(
            self.accepted_visibility,
            self.accepted_scale,
            self.accepted_offset,
        )
    }

    /// True once the renderer has accepted at least one sample, so an
    /// immutable image of this transition exists.
    pub(in crate::shell) const fn is_materialized(&self) -> bool {
        self.accepted_at.is_some()
    }

    pub(in crate::shell) fn effect(&self) -> sweets_config::WindowAnimationType {
        self.spec
            .map_or(sweets_config::WindowAnimationType::Fade, |spec| {
                spec.effect()
            })
    }

    fn sample(&self, alpha: f32, scale: f64, offset: (i32, i32)) -> VisibilitySceneSample {
        VisibilitySceneSample {
            generation: self.generation,
            outer: self.outer,
            geometry_outer: super::motion::transform_layout_rect(
                self.outer, self.outer, scale, offset,
            )
            .unwrap_or(self.outer),
            // A plain slide travels whole: it enters from beyond the edge it is
            // heading for, already complete, so driving its alpha from the same
            // progress that drives its offset would make `slide` read as a fade
            // that happens to move. `slide_fade` is the one bit that asks for
            // both, and every family reaching this machine can ask for it
            alpha: self.spec.map_or(alpha, |spec| spec.projected_alpha(alpha)),
            scale,
            offset,
            effect: self.effect(),
        }
    }

    pub(in crate::shell) fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        self.damage_over(
            super::motion::transition_damage_bounds(
                self.outer,
                visibility_endpoint_offset(self.spec, self.direction, self.distance),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name,
            special,
        )
    }

    /// Damage over an explicit extent, for a transition whose swept area is
    /// not derived from one window rectangle - a whole-output overlay moves
    /// every window it covers.
    pub(in crate::shell) fn damage_over(
        &self,
        geometry: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
        output_name: &str,
        special: bool,
    ) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry,
            output_name: output_name.to_owned(),
            exclusive_output: true,
            special,
        })
    }
}

impl crate::shell::ShellState {
    /// One configured whole-object visual resolved against the object's own
    /// rectangle and the output pacing it
    ///
    /// An unknown output measures the object against itself, which carries it
    /// exactly out of its own footprint. That is bounded and visible, unlike a
    /// zero travel, which would draw `slide` as a transition that never moves.
    ///
    /// The corner tie comes from the layout that placed `view`, because it is
    /// the layout's own stack axis. A floating view is in no stack and takes
    /// the default: its rectangle is wherever the user left it rather than a
    /// slot, so no layout answers for it
    pub(in crate::shell) fn resolve_visibility(
        &self,
        spec: sweets_config::WindowAnimationSpec,
        outer: LayoutRect,
        output_name: &str,
        view: ViewId,
    ) -> ResolvedVisibility {
        let output = self.desktop.output_bounds(output_name).unwrap_or(outer);
        let work_area = self.desktop.output_work_area(output_name).unwrap_or(output);
        let tie = self.desktop.slide_tie_for_view(view).unwrap_or_default();
        ResolvedVisibility::measured(spec, outer, work_area, output, tie)
    }
}

fn visibility_scale(spec: Option<sweets_config::WindowAnimationSpec>, visibility: f64) -> f64 {
    spec.map_or(1.0, |spec| {
        super::motion::whole_object_scale(spec, visibility)
    })
}

fn visibility_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
    visibility: f64,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::motion::whole_object_offset(spec, direction, distance, visibility)
    })
}

fn visibility_endpoint_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    direction: sweets_config::WindowAnimationDirection,
    distance: sweets_config::WindowAnimationDistance,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::motion::whole_object_endpoint_offset(spec, direction, distance)
    })
}

#[cfg(test)]
mod tests {
    use super::{VisibilityDirection, WindowVisibilityFade};
    use crate::{animation::TransitionGeneration, layout::LayoutRect};
    use std::time::Duration;

    fn spec(source: &str, body: &[u8]) -> sweets_config::WindowAnimationSpec {
        sweets_config::load_source(std::path::Path::new(source), body)
            .expect("valid animation config")
            .animations()
            .window_close()
    }

    fn fade_spec() -> sweets_config::WindowAnimationSpec {
        spec(
            "/test/close.lua",
            b"sweets.animations({ window_close = { duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
    }

    fn zoom_spec() -> sweets_config::WindowAnimationSpec {
        spec(
            "/test/close-zoom.lua",
            b"sweets.animations({ window_close = { type = 'zoom', scale = 0.8, duration = 100, curve = { 0, 0, 1, 1 } } })",
        )
    }

    fn slide_spec(direction: &str) -> sweets_config::WindowAnimationSpec {
        let source = format!(
            "sweets.animations({{ window_close = {{ type = 'slide', direction = '{direction}', distance = 48, duration = 100, curve = {{ 0, 0, 1, 1 }} }} }})"
        );
        spec("/test/close-slide.lua", source.as_bytes())
    }

    fn outer() -> LayoutRect {
        LayoutRect::new((10, 20), (100, 80))
    }

    /// These specs all write their distance, so the measurement is inert and
    /// the object stands in for its own output
    fn resolved(spec: sweets_config::WindowAnimationSpec) -> super::ResolvedVisibility {
        super::ResolvedVisibility::measured(
            spec,
            outer(),
            outer(),
            outer(),
            crate::layout::SlideTie::Horizontal,
        )
    }

    fn fade(spec: sweets_config::WindowAnimationSpec) -> WindowVisibilityFade {
        WindowVisibilityFade::new(TransitionGeneration::FIRST, outer(), Some(resolved(spec)))
    }

    #[test]
    fn an_outgoing_transition_waits_for_handoff_then_fades_from_source_to_zero() {
        let mut close = fade(fade_spec());
        assert!(!close.prepare(Duration::ZERO));
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        assert_eq!(close.scene_sample().alpha, 1.0);
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(50)));
        assert!((close.scene_sample().alpha - 0.5).abs() < f32::EPSILON);
        assert!(!close.accept());
        assert!(close.prepare(Duration::from_millis(100)));
        assert_eq!(close.scene_sample().alpha, 0.0);
        assert!(close.accept());
    }

    #[test]
    fn zoom_uses_one_uniform_source_midpoint_and_endpoint() {
        let mut close = fade(zoom_spec());
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        let source = close.scene_sample();
        assert_eq!(source.alpha, 1.0);
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, source.outer);
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(50)));
        let midpoint = close.scene_sample();
        assert!((midpoint.alpha - 0.5).abs() < f32::EPSILON);
        assert!((midpoint.scale - 0.9).abs() < f64::EPSILON);
        assert_eq!(midpoint.geometry_outer, LayoutRect::new((15, 24), (90, 72)));
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(100)));
        let endpoint = close.scene_sample();
        assert_eq!(endpoint.alpha, 0.0);
        assert_eq!(endpoint.scale, 0.8);
        assert_eq!(endpoint.geometry_outer, LayoutRect::new((20, 28), (80, 64)));
        assert!(close.accept());
    }

    #[test]
    fn slide_translates_rigidly_to_its_hidden_endpoint() {
        let mut close = fade(slide_spec("up"));
        assert!(close.begin(VisibilityDirection::Out));
        assert!(close.prepare(Duration::ZERO));
        let source = close.scene_sample();
        assert_eq!(source.offset, (0, 0));
        assert_eq!(source.scale, 1.0);
        assert_eq!(source.geometry_outer, source.outer);
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(50)));
        let midpoint = close.scene_sample();
        assert_eq!(midpoint.offset, (0, -24));
        assert_eq!(midpoint.scale, 1.0);
        assert_eq!(
            midpoint.geometry_outer,
            LayoutRect::new((10, -4), (100, 80))
        );
        assert!(!close.accept());

        assert!(close.prepare(Duration::from_millis(100)));
        let endpoint = close.scene_sample();
        assert_eq!(endpoint.offset, (0, -48));
        assert_eq!(endpoint.scale, 1.0);
        assert_eq!(
            endpoint.geometry_outer,
            LayoutRect::new((10, -28), (100, 80))
        );
        assert!(close.accept());
    }

    #[test]
    fn every_slide_direction_keeps_one_rigid_pose_across_a_reversal() {
        for (direction, endpoint) in [
            ("left", (-48, 0)),
            ("right", (48, 0)),
            ("up", (0, -48)),
            ("down", (0, 48)),
        ] {
            let mut slide = fade(slide_spec(direction));
            assert!(slide.begin(VisibilityDirection::Out));
            assert!(slide.prepare(Duration::ZERO));
            assert!(!slide.accept());

            assert!(slide.prepare(Duration::from_millis(50)));
            let midpoint = slide.scene_sample();
            assert_eq!(midpoint.offset, (endpoint.0 / 2, endpoint.1 / 2));
            assert_eq!(midpoint.scale, 1.0);
            assert_eq!(
                midpoint.geometry_outer,
                LayoutRect::new((10 + endpoint.0 / 2, 20 + endpoint.1 / 2), (100, 80))
            );
            assert!(!slide.accept());

            // Holding for the reverse direction must not move the image.
            slide.hold_for(VisibilityDirection::In);
            assert_eq!(slide.scene_sample().offset, midpoint.offset);
            assert!(slide.begin(VisibilityDirection::In));
            assert!(slide.prepare(Duration::from_millis(60)));
            assert_eq!(slide.scene_sample().offset, midpoint.offset);
        }
    }

    #[test]
    fn an_incoming_transition_reverses_from_the_last_accepted_sample() {
        let mut restore = fade(zoom_spec());
        assert!(restore.begin(VisibilityDirection::Out));
        assert!(restore.prepare(Duration::ZERO));
        assert!(!restore.accept());
        assert!(restore.prepare(Duration::from_millis(50)));
        assert!(!restore.accept());

        let midpoint = restore.scene_sample();

        // A reversal holds the exact midpoint, then travels to full presence.
        restore.hold_for(VisibilityDirection::In);
        let held = restore.scene_sample();
        assert_eq!(held.alpha, midpoint.alpha);
        assert_eq!(held.scale, midpoint.scale);
        assert_eq!(held.offset, midpoint.offset);
        assert_eq!(held.geometry_outer, midpoint.geometry_outer);
        assert!(restore.is_waiting_for(VisibilityDirection::In));
        assert!(!restore.begin(VisibilityDirection::Out));
        assert!(restore.begin(VisibilityDirection::In));
        assert!(restore.prepare(Duration::from_millis(50)));
        let source = restore.scene_sample();
        assert_eq!(source.alpha, midpoint.alpha);
        assert_eq!(source.scale, midpoint.scale);
        assert_eq!(source.geometry_outer, midpoint.geometry_outer);
        assert!(!restore.accept());

        // Halfway back doubles every component towards full presence.
        assert!(restore.prepare(Duration::from_millis(100)));
        let reverse_midpoint = restore.scene_sample();
        assert!((reverse_midpoint.alpha - 0.75).abs() < f32::EPSILON);
        assert!((reverse_midpoint.scale - 0.95).abs() < f64::EPSILON);
        assert_eq!(
            reverse_midpoint.geometry_outer,
            LayoutRect::new((13, 22), (95, 76))
        );
        assert!(!restore.accept());

        assert!(restore.prepare(Duration::from_millis(150)));
        let endpoint = restore.scene_sample();
        assert_eq!(endpoint.alpha, 1.0);
        assert_eq!(endpoint.scale, 1.0);
        assert!(restore.accept());
    }

    #[test]
    fn a_cover_without_a_spec_never_animates_and_stays_held() {
        let mut cover = WindowVisibilityFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            None,
        );
        assert!(!cover.begin(VisibilityDirection::Out));
        assert!(cover.is_waiting());
        assert!(!cover.prepare(Duration::ZERO));
        assert_eq!(cover.scene_sample().alpha, 1.0);
    }
}
