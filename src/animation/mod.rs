#![allow(
    dead_code,
    reason = "Phase 9 keeps shared timing primitives ready for later transition families"
)]
#![allow(
    unused_imports,
    reason = "Phase 9 exposes one internal animation boundary as families are added incrementally"
)]

mod bezier;
mod geometry;
mod profile;
mod timeline;

use std::time::Duration;

pub(crate) use bezier::{BezierError, CubicBezier, TimingFunction};
pub(crate) use geometry::{
    GeometryError, interpolate_i32, interpolate_nonnegative_i32, interpolate_position_i32,
};
pub(crate) use profile::{
    AnimationActivity, AnimationFamily, AnimationMember, AnimationOwner, AnimationProfiler,
};
pub(crate) use timeline::{Timeline, TimelineError};

/// identity assigned to one immutable transition description
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct TransitionGeneration(u64);

impl TransitionGeneration {
    pub(crate) const FIRST: Self = Self(1);

    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    pub(crate) const fn next(self) -> Self {
        let next = self.0.wrapping_add(1);
        Self(if next == 0 { 1 } else { next })
    }
}

/// one frozen time sample
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AnimationFrameSample {
    generation: TransitionGeneration,
    sampled_at: Duration,
}

impl AnimationFrameSample {
    pub(crate) const fn new(generation: TransitionGeneration, sampled_at: Duration) -> Self {
        Self {
            generation,
            sampled_at,
        }
    }

    pub(crate) const fn generation(self) -> TransitionGeneration {
        self.generation
    }

    pub(crate) const fn sampled_at(self) -> Duration {
        self.sampled_at
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TestClock {
    now: Duration,
}

#[cfg(test)]
impl TestClock {
    pub(crate) const fn at(now: Duration) -> Self {
        Self { now }
    }

    pub(crate) const fn now(self) -> Duration {
        self.now
    }

    pub(crate) fn advance(&mut self, amount: Duration) {
        self.now = self.now.saturating_add(amount);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{AnimationFrameSample, TestClock, TransitionGeneration};

    #[test]
    fn generation_and_fake_time_are_deterministic_and_nonzero() {
        let generation = TransitionGeneration::FIRST;
        let mut clock = TestClock::at(Duration::from_millis(20));
        let first = AnimationFrameSample::new(generation, clock.now());
        clock.advance(Duration::from_millis(5));
        let second = AnimationFrameSample::new(generation.next(), clock.now());

        assert_eq!(first.generation().get(), 1);
        assert_eq!(first.sampled_at(), Duration::from_millis(20));
        assert_eq!(second.generation().get(), 2);
        assert_eq!(second.sampled_at(), Duration::from_millis(25));
        assert_eq!(TransitionGeneration(u64::MAX).next().get(), 1);
    }
}
