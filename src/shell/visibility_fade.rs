//! Whole-object visibility transition for a held window image.
//!
//! Closing, vacated-slot cover, minimize, and restore all animate the same
//! thing: one frozen presentation moving between fully present and fully
//! hidden. They differ only in direction and in the policy that owns them, so
//! the state machine lives here and the owning modules keep their own
//! admission, barrier, and retirement rules.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::{
    animation::{AnimationFrameSample, Timeline, TransitionGeneration},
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
    },
}

pub(super) struct WindowVisibilityFade {
    generation: TransitionGeneration,
    outer: LayoutRect,
    accepted_visibility: f32,
    accepted_scale: f64,
    accepted_offset: (i32, i32),
    pending: Option<PendingVisibilitySample>,
    phase: VisibilityPhase,
    spec: Option<sweets_config::WindowAnimationSpec>,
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
    pub(super) fn new(
        generation: TransitionGeneration,
        outer: LayoutRect,
        spec: Option<sweets_config::WindowAnimationSpec>,
    ) -> Self {
        Self {
            generation,
            outer,
            accepted_visibility: 1.0,
            accepted_scale: 1.0,
            accepted_offset: (0, 0),
            pending: None,
            phase: VisibilityPhase::Waiting(VisibilityDirection::Out),
            spec,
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
        let direction = match self.phase {
            VisibilityPhase::Waiting(_) => return false,
            VisibilityPhase::Running { direction, .. } if pending.endpoint => {
                self.settle_at(direction);
                return true;
            }
            VisibilityPhase::Running { .. } => return false,
            VisibilityPhase::Source(direction) => direction,
        };
        let timeline = self.spec.and_then(|spec| {
            Timeline::from_config(
                true,
                f64::from(self.accepted_visibility),
                direction.endpoint(),
                pending.frame.sampled_at(),
                spec.animation(),
            )
            .ok()
            .flatten()
        });
        let Some(timeline) = timeline else {
            self.settle_at(direction);
            return true;
        };
        self.phase = VisibilityPhase::Running {
            timeline,
            direction,
        };
        false
    }

    fn settle_at(&mut self, direction: VisibilityDirection) {
        let endpoint = direction.endpoint();
        self.accepted_visibility = endpoint as f32;
        self.accepted_scale = visibility_scale(self.spec, endpoint);
        self.accepted_offset = visibility_offset(self.spec, endpoint);
    }

    pub(super) fn scene_sample(&self) -> VisibilitySceneSample {
        let (alpha, scale, offset) = self.pending.map_or(
            (
                self.accepted_visibility,
                self.accepted_scale,
                self.accepted_offset,
            ),
            |pending| (pending.visibility, pending.scale, pending.offset),
        );
        VisibilitySceneSample {
            generation: self.generation,
            outer: self.outer,
            geometry_outer: super::open_fade::transform_layout_rect(
                self.outer, self.outer, scale, offset,
            )
            .unwrap_or(self.outer),
            alpha,
            scale,
            offset,
            effect: self
                .spec
                .map_or(sweets_config::WindowAnimationType::Fade, |spec| {
                    spec.effect()
                }),
        }
    }

    pub(super) fn damage(&self, output_name: &str, special: bool) -> Option<SceneDamage> {
        self.pending?;
        Some(SceneDamage {
            id: self.damage_id.clone(),
            commit: self.damage_commit,
            geometry: super::open_fade::transition_damage_bounds(
                self.outer,
                visibility_endpoint_offset(self.spec),
                crate::rendering::MAX_EXPANDED_RADIUS,
            ),
            output_name: output_name.to_owned(),
            exclusive_output: true,
            special,
        })
    }
}

fn visibility_scale(spec: Option<sweets_config::WindowAnimationSpec>, visibility: f64) -> f64 {
    spec.map_or(1.0, |spec| {
        super::open_fade::whole_object_scale(spec, visibility)
    })
}

fn visibility_offset(
    spec: Option<sweets_config::WindowAnimationSpec>,
    visibility: f64,
) -> (i32, i32) {
    spec.map_or((0, 0), |spec| {
        super::open_fade::whole_object_offset(spec, visibility)
    })
}

fn visibility_endpoint_offset(spec: Option<sweets_config::WindowAnimationSpec>) -> (i32, i32) {
    spec.map_or((0, 0), super::open_fade::whole_object_endpoint_offset)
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
