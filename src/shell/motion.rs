//! One geometry motion per view.
//!
//! Movement and resize were two state machines with the same shape: a phase
//! that starts at the source, runs a timeline, and finishes at the target; a
//! pending sample the renderer prepares; an accepted sample it settles on; and
//! the generation, output, spec and damage bookkeeping around them. They were
//! never simultaneous for one view - a relayout gives each member either a
//! translation or a resize, never both - so the pair was a `MotionKind` written
//! out twice.
//!
//! Two copies of a timing machine drift. This one already had: the resize copy
//! grew a `Held` phase that movement never received, so holding a presentation
//! froze one family and not the other.
//!
//! The shared machine lives in [`MotionCore`]; only the geometry each kind
//! interpolates differs.

use std::time::Duration;

use smithay::backend::renderer::{element::Id, utils::CommitCounter};

use crate::animation::{AnimationFrameSample, Timeline, TransitionGeneration};

#[derive(Clone, Copy, Debug)]
pub(super) enum MotionPhase {
    Source,
    Running(Timeline),
    /// Frozen at its accepted sample while a newer round takes ownership.
    Held,
}

/// What accepting one prepared frame did to the motion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MotionAccept {
    /// The sample belonged to a superseded generation, or none was pending.
    Rejected,
    /// The timeline is now running, or continues to run.
    Running,
    /// The motion reached its target and should be retired.
    Endpoint,
}

/// Timing, identity and damage bookkeeping shared by every geometry motion.
pub(super) struct MotionCore {
    generation: TransitionGeneration,
    output_name: String,
    spec: sweets_config::AnimationSpec,
    phase: MotionPhase,
    damage_id: Id,
    damage_commit: CommitCounter,
}

impl MotionCore {
    pub(super) fn new(
        generation: TransitionGeneration,
        output_name: String,
        spec: sweets_config::AnimationSpec,
    ) -> Self {
        Self {
            generation,
            output_name,
            spec,
            phase: MotionPhase::Source,
            damage_id: Id::new(),
            damage_commit: CommitCounter::default(),
        }
    }

    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.generation
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(super) const fn is_source_phase(&self) -> bool {
        matches!(self.phase, MotionPhase::Source)
    }

    pub(super) const fn is_held(&self) -> bool {
        matches!(self.phase, MotionPhase::Held)
    }

    pub(super) const fn hold(&mut self) {
        self.phase = MotionPhase::Held;
    }

    pub(super) fn damage_id(&self) -> &Id {
        &self.damage_id
    }

    pub(super) const fn damage_commit(&self) -> CommitCounter {
        self.damage_commit
    }

    /// Opens one frame sample.
    ///
    /// Returns the interpolation progress and whether this frame reaches the
    /// endpoint, or `None` when the motion is held and must not advance.
    pub(super) fn begin_sample(&mut self, sampled_at: Duration) -> Option<(f64, bool)> {
        let (progress, endpoint) = match self.phase {
            MotionPhase::Source => (0.0, false),
            MotionPhase::Running(timeline) => (
                timeline.bounded_progress(sampled_at),
                timeline.is_done(sampled_at),
            ),
            MotionPhase::Held => return None,
        };
        self.damage_commit.increment();
        Some((progress, endpoint))
    }

    pub(super) fn frame(&self, sampled_at: Duration) -> AnimationFrameSample {
        AnimationFrameSample::new(self.generation, sampled_at)
    }

    /// Applies one prepared frame that the renderer accepted.
    pub(super) fn accept_frame(
        &mut self,
        frame: AnimationFrameSample,
        endpoint: bool,
    ) -> MotionAccept {
        if frame.generation() != self.generation {
            return MotionAccept::Rejected;
        }
        match self.phase {
            MotionPhase::Source => {
                let timeline = Timeline::from_config(true, 0.0, 1.0, frame.sampled_at(), self.spec)
                    .ok()
                    .flatten();
                if let Some(timeline) = timeline {
                    self.phase = MotionPhase::Running(timeline);
                    MotionAccept::Running
                } else {
                    MotionAccept::Endpoint
                }
            }
            MotionPhase::Running(_) if endpoint => MotionAccept::Endpoint,
            MotionPhase::Running(_) => MotionAccept::Running,
            MotionPhase::Held => MotionAccept::Rejected,
        }
    }
}

/// The one geometry motion a view can own.
///
/// A relayout gives each member either a translation or a resize, never both,
/// so this is a kind rather than two fields. Later transition families become
/// further variants rather than further fields.
pub(super) enum GeometryMotion {
    Move(super::movement::WindowMovement),
    Resize(super::resize::WindowResize),
}

impl GeometryMotion {
    pub(super) const fn as_move(&self) -> Option<&super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(super) const fn as_move_mut(&mut self) -> Option<&mut super::movement::WindowMovement> {
        match self {
            Self::Move(movement) => Some(movement),
            Self::Resize(_) => None,
        }
    }

    pub(super) const fn as_resize(&self) -> Option<&super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }

    pub(super) const fn as_resize_mut(&mut self) -> Option<&mut super::resize::WindowResize> {
        match self {
            Self::Resize(resize) => Some(resize),
            Self::Move(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MotionAccept, MotionCore, MotionPhase};
    use std::time::Duration;

    #[test]
    fn a_held_motion_neither_samples_nor_accepts() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        core.hold();
        assert!(core.is_held());
        // Holding freezes the accepted sample: no new frame is opened, and a
        // frame prepared before the hold cannot advance the timeline.
        assert!(core.begin_sample(Duration::from_millis(10)).is_none());
        let frame = core.frame(Duration::from_millis(10));
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Rejected);
    }

    #[test]
    fn the_first_accepted_frame_starts_the_timeline() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        assert!(core.is_source_phase());
        let (progress, endpoint) = core.begin_sample(Duration::ZERO).expect("source samples");
        assert!((progress - 0.0).abs() < f64::EPSILON);
        assert!(!endpoint);
        let frame = core.frame(Duration::ZERO);
        assert_eq!(core.accept_frame(frame, false), MotionAccept::Running);
        assert!(matches!(core.phase, MotionPhase::Running(_)));
    }

    #[test]
    fn a_superseded_generation_is_rejected() {
        let mut core = MotionCore::new(
            crate::animation::TransitionGeneration::FIRST,
            "DP-1".to_owned(),
            sweets_config::AnimationSpec::default(),
        );
        let stale = crate::animation::AnimationFrameSample::new(
            crate::animation::TransitionGeneration::FIRST.next(),
            Duration::ZERO,
        );
        assert_eq!(core.accept_frame(stale, true), MotionAccept::Rejected);
    }
}
