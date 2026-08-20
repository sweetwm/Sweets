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
    animation::{AnimationFrameSample, Timeline, TimingFunction, TransitionGeneration},
    layout::LayoutRect,
};

use super::hit_test::SceneDamage;

/// Which endpoint the transition is travelling towards. Visibility is always
/// expressed as 1.0 present and 0.0 hidden, so both directions share one
/// timeline space and one set of whole-object transforms.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum VisibilityDirection {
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
        /// True once [`WindowVisibilityFade::hurry`] has retargeted this
        /// timeline, so a repeated request cannot restart the travel.
        hurried: bool,
    },
}

pub(super) struct WindowVisibilityFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    accepted_visibility: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingVisibilitySample>,
    /// When the renderer last accepted a sample. `None` until the first one,
    /// which is also what proves a renderer-owned image exists.
    accepted_at: Option<Duration>,
    phase: VisibilityPhase,
    spec: Option<sweets_config::WindowAnimationSpec>,
    /// A pending request to finish the remaining travel within this long.
    hurry: Option<Duration>,
    damage_id: Id,
    damage_commit: CommitCounter,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct VisibilitySceneSample {
    pub(super) generation: TransitionGeneration,
    pub(super) outer: LayoutRect,
    pub(super) geometry_outer: LayoutRect,
    pub(super) alpha: f32,
    pub(super) scale: f64,
    pub(super) offset: (i32, i32),
    pub(super) effect: sweets_config::WindowAnimationType,
}

impl WindowVisibilityFade {
    /// A presentation that is fully present and held until its owner releases
    /// it: a closing window, a vacated slot cover, or a minimizing window.
    pub(super) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<sweets_config::WindowAnimationSpec>,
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
    pub(super) fn entering(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: sweets_config::WindowAnimationSpec,
    ) -> Self {
        Self::travelling(generation, outer, spec, 0.0, VisibilityDirection::In)
    }

    /// A presentation already travelling from a known visibility.
    ///
    /// A group transition that reverses mid-flight resumes this way: its
    /// replacement starts from the sample the user last saw rather than from a
    /// fresh endpoint, which is the same rule [`Self::hold_for`] gives the
    /// transitions that can outlive their reversal.
    pub(super) fn travelling(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: sweets_config::WindowAnimationSpec,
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
        spec: Option<sweets_config::WindowAnimationSpec>,
        visibility: f32,
        phase: VisibilityPhase,
    ) -> Self {
        Self {
            generation,
            outer,
            accepted_visibility: visibility,
            accepted_scale: visibility_scale(spec, f64::from(visibility)),
            accepted_offset: visibility_offset(spec, f64::from(visibility)),
            pending: None,
            accepted_at: None,
            phase,
            spec,
            hurry: None,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) const fn outer(&self) -> LayoutRect {
        self.outer
    }

    pub(super) const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) const fn is_waiting(&self) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(_))
    }

    pub(super) fn is_waiting_for(&self, direction: VisibilityDirection) -> bool {
        matches!(self.phase, VisibilityPhase::Waiting(waiting) if waiting == direction)
    }

    /// Returns to the held state so a reversal can restart from the sample the
    /// user last saw instead of from a fresh endpoint.
    pub(super) fn hold_for(&mut self, direction: VisibilityDirection) {
        self.pending = None;
        self.phase = VisibilityPhase::Waiting(direction);
    }

    /// Releases the held image. Returns false when this transition cannot
    /// animate, so its owner retires the presentation immediately.
    pub(super) fn begin(&mut self, direction: VisibilityDirection) -> bool {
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

    pub(super) fn disable(&mut self) {
        self.spec = None;
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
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
            offset: visibility_offset(self.spec, f64::from(visibility)),
            endpoint,
        });
        true
    }

    /// Returns true once the travelled endpoint is accepted, which is the
    /// owner's signal to retire the presentation.
    pub(super) fn accept(&mut self) -> bool {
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
            // A hurry that arrived while this sample was in flight retargets
            // now, from the sample the renderer just accepted.
            VisibilityPhase::Running {
                direction,
                hurried: false,
                ..
            } if self.hurry.is_some() => {
                self.start_travel(direction, pending.frame.sampled_at());
                return false;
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
        let hurried = self.hurry.is_some();
        let Some(timeline) = self.timeline(direction, start) else {
            return false;
        };
        self.phase = VisibilityPhase::Running {
            timeline,
            direction,
            hurried,
        };
        true
    }

    /// The timeline for the remaining travel: the hurried one when a bound has
    /// been requested, otherwise the configured pace.
    fn timeline(&self, direction: VisibilityDirection, start: Duration) -> Option<Timeline> {
        let source = f64::from(self.accepted_visibility);
        let endpoint = direction.endpoint();
        let Some(within) = self.hurry else {
            return self.spec.and_then(|spec| {
                Timeline::from_config(true, source, endpoint, start, spec.animation())
                    .ok()
                    .flatten()
            });
        };
        // Scaling by what is left keeps a hurried travel from extending one
        // that is nearly finished.
        let remaining = (endpoint - source).abs().max(f64::EPSILON);
        let duration = within.mul_f64(remaining).max(Duration::from_millis(1));
        Timeline::new(source, endpoint, start, duration, TimingFunction::Linear)
            .ok()
            .flatten()
    }

    /// Asks for the remaining travel to finish within `within` rather than at
    /// the configured pace, without restarting or extending it.
    ///
    /// A rapid second map uses this: the opening already on screen must reach
    /// its endpoint quickly so the next topology round can take ownership of a
    /// finished image. Repeating the request is a no-op, and a request made
    /// while a sample is in flight applies when that sample is accepted.
    pub(super) fn hurry(&mut self, within: Duration) {
        if self.hurry.is_some() {
            return;
        }
        self.hurry = Some(within);
        let (VisibilityPhase::Running { direction, .. } | VisibilityPhase::Source(direction)) =
            self.phase
        else {
            return;
        };
        // Before the first accepted frame there is no sample to travel from,
        // so the request waits for one instead of starting from nothing.
        if let (None, Some(accepted_at)) = (self.pending, self.accepted_at) {
            self.start_travel(direction, accepted_at);
        }
    }

    fn settle_at(&mut self, direction: VisibilityDirection) {
        let endpoint = direction.endpoint();
        self.accepted_visibility = endpoint as f32;
        self.accepted_scale = visibility_scale(self.spec, endpoint);
        self.accepted_offset = visibility_offset(self.spec, endpoint);
    }

    /// The sample to draw: the one in flight, or the last accepted one.
    pub(super) fn scene_sample(&self) -> VisibilitySceneSample {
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

    /// The last sample the renderer accepted, which is the only valid source
    /// for an interruption: a sample still in flight was never presented.
    pub(super) fn accepted_sample(&self) -> VisibilitySceneSample {
        self.sample(
            self.accepted_visibility,
            self.accepted_scale,
            self.accepted_offset,
        )
    }

    /// True once the renderer has accepted at least one sample, so an
    /// immutable image of this transition exists.
    pub(super) const fn is_materialized(&self) -> bool {
        self.accepted_at.is_some()
    }

    pub(super) fn effect(&self) -> sweets_config::WindowAnimationType {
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
            alpha,
            scale,
            offset,
            effect: self.effect(),
        }
    }

    pub(super) fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        self.damage_over(
            super::motion::transition_damage_bounds(
                self.outer,
                visibility_endpoint_offset(self.spec),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name,
            special,
        )
    }

    /// Damage over an explicit extent, for a transition whose swept area is
    /// not derived from one window rectangle - a whole-output overlay moves
    /// every window it covers.
    pub(super) fn damage_over(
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

fn visibility_scale(spec: Option<sweets_config::WindowAnimationSpec>, visibility: f64) -> f64 {
    spec.map_or(1.0, |spec| {
        super::motion::whole_object_scale(spec, visibility)
    })
}

fn visibility_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    visibility: f64,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::motion::whole_object_offset(spec, visibility)
    })
}

fn visibility_endpoint_offset(spec: Option<sweets_config::WindowAnimationSpec>) -> (i32, i32) {
    spec.map_or((0, 0), super::motion::whole_object_endpoint_offset)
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

    fn fade(spec: sweets_config::WindowAnimationSpec) -> WindowVisibilityFade {
        WindowVisibilityFade::new(
            TransitionGeneration::FIRST,
            LayoutRect::new((10, 20), (100, 80)),
            Some(spec),
        )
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
