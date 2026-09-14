use std::{fmt, time::Duration};

use super::{CubicBezier, TimingFunction};

/// invalid scalar timeline input or sampled range
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TimelineError {
    NonFiniteEndpoint,
    NonFiniteRange,
}

impl fmt::Display for TimelineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteEndpoint => {
                formatter.write_str("animation timeline endpoints must be finite")
            }
            Self::NonFiniteRange => {
                formatter.write_str("animation timeline interpolation exceeded a finite range")
            }
        }
    }
}

/// one bounded scalar interpolation with exact endpoints
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timeline {
    source: f64,
    target: f64,
    start: Duration,
    duration: Duration,
    timing: TimingFunction,
}

impl Timeline {
    /// constructs no runtime state when either gate is disabled or duration is zero
    pub(crate) fn from_config(
        master_enabled: bool,
        source: f64,
        target: f64,
        start: Duration,
        spec: sweets_config::AnimationSpec,
    ) -> Result<Option<Self>, TimelineError> {
        if !master_enabled || !spec.enabled() || spec.duration().is_zero() {
            return Ok(None);
        }
        let duration = Duration::from_millis(u64::from(spec.duration().milliseconds()));
        Self::new(
            source,
            target,
            start,
            duration,
            TimingFunction::CubicBezier(CubicBezier::from_config(spec.curve())),
        )
    }

    pub(crate) fn new(
        source: f64,
        target: f64,
        start: Duration,
        duration: Duration,
        timing: TimingFunction,
    ) -> Result<Option<Self>, TimelineError> {
        if !source.is_finite() || !target.is_finite() {
            return Err(TimelineError::NonFiniteEndpoint);
        }
        if !(target - source).is_finite() {
            return Err(TimelineError::NonFiniteRange);
        }
        if duration.is_zero() {
            return Ok(None);
        }
        Ok(Some(Self {
            source,
            target,
            start,
            duration,
            timing,
        }))
    }

    pub(crate) const fn source(self) -> f64 {
        self.source
    }

    pub(crate) const fn duration(self) -> Duration {
        self.duration
    }

    pub(crate) fn raw_progress(self, sample: Duration) -> f64 {
        if sample <= self.start {
            return 0.0;
        }
        let elapsed = sample.saturating_sub(self.start);
        if elapsed >= self.duration {
            return 1.0;
        }
        elapsed.as_secs_f64() / self.duration.as_secs_f64()
    }

    pub(crate) fn progress(self, sample: Duration) -> f64 {
        self.timing.sample(self.raw_progress(sample))
    }

    pub(crate) fn bounded_progress(self, sample: Duration) -> f64 {
        self.progress(sample).clamp(0.0, 1.0)
    }

    pub(crate) fn is_done(self, sample: Duration) -> bool {
        sample.saturating_sub(self.start) >= self.duration
    }

    pub(crate) fn value(self, sample: Duration) -> Result<f64, TimelineError> {
        if sample <= self.start {
            return Ok(self.source);
        }
        if self.is_done(sample) {
            return Ok(self.target);
        }
        interpolate(self.source, self.target, self.progress(sample))
    }

    pub(crate) fn bounded_value(self, sample: Duration) -> Result<f64, TimelineError> {
        if sample <= self.start {
            return Ok(self.source);
        }
        if self.is_done(sample) {
            return Ok(self.target);
        }
        interpolate(self.source, self.target, self.bounded_progress(sample))
    }

    /// retargeting samples the exact current value and restarts the captured
    /// configured duration. Elapsed time is never accumulated or extended
    pub(crate) fn retarget(
        self,
        sample: Duration,
        target: f64,
        master_enabled: bool,
        spec: sweets_config::AnimationSpec,
    ) -> Result<Option<Self>, TimelineError> {
        Self::from_config(master_enabled, self.value(sample)?, target, sample, spec)
    }
}

fn interpolate(source: f64, target: f64, progress: f64) -> Result<f64, TimelineError> {
    let value = source + (target - source) * progress;
    value
        .is_finite()
        .then_some(value)
        .ok_or(TimelineError::NonFiniteRange)
}

#[cfg(test)]
mod tests {
    use std::{path::Path, time::Duration};

    use super::{Timeline, TimelineError};
    use crate::animation::{CubicBezier, TimingFunction};

    fn linear(source: f64, target: f64, start_ms: u64, duration_ms: u64) -> Timeline {
        Timeline::new(
            source,
            target,
            Duration::from_millis(start_ms),
            Duration::from_millis(duration_ms),
            TimingFunction::Linear,
        )
        .expect("valid timeline")
        .expect("non-zero test duration")
    }

    fn configured(source: &str) -> sweets_config::AnimationsConfig {
        sweets_config::load_source(Path::new("/test/animation-timeline.lua"), source.as_bytes())
            .expect("test config is valid")
            .animations()
    }

    #[test]
    fn source_quarter_midpoint_end_after_end_and_reverse_are_exact() {
        let forward = linear(10.0, 20.0, 100, 200);
        assert_eq!(forward.value(Duration::from_millis(100)), Ok(10.0));
        assert_eq!(forward.value(Duration::from_millis(150)), Ok(12.5));
        assert_eq!(forward.value(Duration::from_millis(200)), Ok(15.0));
        assert_eq!(forward.value(Duration::from_millis(300)), Ok(20.0));
        assert_eq!(forward.value(Duration::from_secs(100)), Ok(20.0));

        let reverse = linear(20.0, -20.0, 0, 100);
        assert_eq!(reverse.value(Duration::from_millis(25)), Ok(10.0));
        assert_eq!(reverse.value(Duration::from_millis(50)), Ok(0.0));
        assert_eq!(reverse.value(Duration::from_millis(100)), Ok(-20.0));
    }

    #[test]
    fn disabled_and_zero_duration_specs_create_no_timeline() {
        let disabled_master =
            configured("sweets.animations({ enabled = false, window_move = { duration = 220 } })");
        assert_eq!(
            Timeline::from_config(
                disabled_master.enabled(),
                0.0,
                1.0,
                Duration::ZERO,
                disabled_master.window_move(),
            ),
            Ok(None)
        );

        let disabled_family =
            configured("sweets.animations({ enabled = true, window_move = { enabled = false } })");
        assert_eq!(
            Timeline::from_config(
                disabled_family.enabled(),
                0.0,
                1.0,
                Duration::ZERO,
                disabled_family.window_move(),
            ),
            Ok(None)
        );

        let zero =
            configured("sweets.animations({ enabled = true, window_move = { duration = 0 } })");
        assert_eq!(
            Timeline::from_config(zero.enabled(), 0.0, 1.0, Duration::ZERO, zero.window_move(),),
            Ok(None)
        );
    }

    #[test]
    fn overshoot_remains_finite_and_bounded_properties_clamp() {
        let curve = CubicBezier::new(0.2, 4.0, 0.8, 4.0).expect("valid overshoot curve");
        let timeline = Timeline::new(
            0.0,
            1.0,
            Duration::ZERO,
            Duration::from_millis(100),
            TimingFunction::CubicBezier(curve),
        )
        .expect("valid timeline")
        .expect("non-zero duration");
        let sample = Duration::from_millis(50);
        assert!(timeline.value(sample).expect("finite sample") > 1.0);
        assert_eq!(timeline.bounded_value(sample), Ok(1.0));
        assert_eq!(timeline.value(Duration::from_millis(100)), Ok(1.0));
    }

    #[test]
    fn repeated_retargets_preserve_source_and_restart_one_bounded_duration() {
        let animations = configured(
            "sweets.animations({ enabled = true, window_move = { duration = 220, curve = { 0, 0, 1, 1 } } })",
        );
        let spec = animations.window_move();
        let mut timeline =
            Timeline::from_config(animations.enabled(), 0.0, 100.0, Duration::ZERO, spec)
                .expect("valid timeline")
                .expect("enabled non-zero timeline");

        for step in 1..=4_096 {
            let sample = Duration::from_millis(step * 3);
            let source = timeline.value(sample).expect("finite source");
            let target = if step % 2 == 0 { 100.0 } else { -100.0 };
            timeline = timeline
                .retarget(sample, target, animations.enabled(), spec)
                .expect("finite retarget")
                .expect("enabled non-zero timeline");
            assert_eq!(timeline.source(), source);
            assert_eq!(timeline.value(sample), Ok(source));
            assert_eq!(timeline.duration(), Duration::from_millis(220));
        }
    }

    #[test]
    fn nonfinite_and_overflowing_ranges_are_rejected() {
        assert_eq!(
            Timeline::new(
                f64::NAN,
                1.0,
                Duration::ZERO,
                Duration::from_millis(1),
                TimingFunction::Linear,
            ),
            Err(TimelineError::NonFiniteEndpoint)
        );
        assert_eq!(
            Timeline::new(
                -f64::MAX,
                f64::MAX,
                Duration::ZERO,
                Duration::from_millis(1),
                TimingFunction::Linear,
            ),
            Err(TimelineError::NonFiniteRange)
        );
    }
}
