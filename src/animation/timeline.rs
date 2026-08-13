use std::{fmt, time::Duration};

use super::{CubicBezier, TimingFunction};

/// Invalid scalar timeline input or sampled range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TimelineError {
    NonFiniteEndpoint,
    NonFiniteRange,
    InvalidTiming,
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
            Self::InvalidTiming => {
                formatter.write_str("validated animation timing could not be constructed")
            }
        }
    }
}

/// One bounded scalar interpolation with exact endpoints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timeline {
    source: f64,
    target: f64,
    start: Duration,
    duration: Duration,
    timing: TimingFunction,
}

impl Timeline {
    /// Constructs a configured cubic timeline, or no timeline when gated off.
    pub(crate) fn from_config(
        source: f64,
        target: f64,
        start: Duration,
        spec: sweets_config::AnimationSpec,
    ) -> Result<Option<Self>, TimelineError> {
        if !spec.enabled() || spec.duration().is_zero() {
            return Ok(None);
        }
        let [x1, y1, x2, y2] = spec.curve().control_points();
        let curve = CubicBezier::new(x1, y1, x2, y2).map_err(|_| TimelineError::InvalidTiming)?;
        Self::new(
            source,
            target,
            start,
            Duration::from_millis(u64::from(spec.duration().milliseconds())),
            TimingFunction::CubicBezier(curve),
        )
    }

    /// Returns no active timeline for zero duration.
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

    pub(crate) const fn target(self) -> f64 {
        self.target
    }

    pub(crate) const fn start(self) -> Duration {
        self.start
    }

    pub(crate) const fn duration(self) -> Duration {
        self.duration
    }

    pub(crate) const fn timing(self) -> TimingFunction {
        self.timing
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

    pub(crate) fn clamped_progress(self, sample: Duration) -> f64 {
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

    pub(crate) fn clamped_value(self, sample: Duration) -> Result<f64, TimelineError> {
        if sample <= self.start {
            return Ok(self.source);
        }
        if self.is_done(sample) {
            return Ok(self.target);
        }
        interpolate(self.source, self.target, self.clamped_progress(sample))
    }

    /// Restarts at the exact value sampled from this timeline.
    pub(crate) fn restart_from(
        self,
        sample: Duration,
        target: f64,
        duration: Duration,
        timing: TimingFunction,
    ) -> Result<Option<Self>, TimelineError> {
        Self::new(self.value(sample)?, target, sample, duration, timing)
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

    #[test]
    fn exact_before_start_start_end_and_after_end_values() {
        let timeline = linear(10.0, 20.0, 100, 200);
        assert_eq!(timeline.value(Duration::from_millis(99)), Ok(10.0));
        assert_eq!(timeline.value(Duration::from_millis(100)), Ok(10.0));
        assert_eq!(timeline.value(Duration::from_millis(200)), Ok(15.0));
        assert_eq!(timeline.value(Duration::from_millis(300)), Ok(20.0));
        assert_eq!(timeline.value(Duration::from_secs(100)), Ok(20.0));
        assert!(!timeline.is_done(Duration::from_millis(299)));
        assert!(timeline.is_done(Duration::from_millis(300)));
    }

    #[test]
    fn maximum_public_duration_keeps_exact_endpoints() {
        let timeline = linear(-2.0, 3.0, 50, 5_000);
        assert_eq!(timeline.value(Duration::from_millis(50)), Ok(-2.0));
        assert_eq!(timeline.value(Duration::from_millis(2_550)), Ok(0.5));
        assert_eq!(timeline.value(Duration::from_millis(5_050)), Ok(3.0));
        assert_eq!(timeline.value(Duration::from_secs(10)), Ok(3.0));
    }

    #[test]
    fn zero_duration_constructs_no_active_timeline() {
        assert_eq!(
            Timeline::new(
                0.0,
                1.0,
                Duration::ZERO,
                Duration::ZERO,
                TimingFunction::Linear,
            ),
            Ok(None)
        );
    }

    #[test]
    fn disabled_and_zero_duration_config_construct_no_timeline() {
        let config = sweets_config::load_source(
            Path::new("/test/animation-timeline.lua"),
            br#"
                sweets.animations({
                    window_move = { enabled = false },
                    window_resize = { duration = 0 },
                })
            "#,
        )
        .expect("test config is valid");
        assert_eq!(
            Timeline::from_config(0.0, 1.0, Duration::ZERO, config.animations().window_move(),),
            Ok(None)
        );
        assert_eq!(
            Timeline::from_config(
                0.0,
                1.0,
                Duration::ZERO,
                config.animations().window_resize(),
            ),
            Ok(None)
        );
    }

    #[test]
    fn restart_is_position_continuous() {
        let timeline = linear(0.0, 100.0, 0, 1000);
        let sample = Duration::from_millis(375);
        let restarted = timeline
            .restart_from(
                sample,
                -20.0,
                Duration::from_millis(250),
                TimingFunction::Linear,
            )
            .expect("restart input remains finite")
            .expect("restart duration is non-zero");
        assert_eq!(timeline.value(sample), restarted.value(sample));
        assert_eq!(restarted.source(), 37.5);
        assert_eq!(restarted.value(Duration::from_millis(625)), Ok(-20.0));
    }

    #[test]
    fn overshoot_is_available_but_bounded_properties_can_clamp() {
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
        assert_eq!(timeline.clamped_value(sample), Ok(1.0));
        assert_eq!(timeline.value(Duration::from_millis(100)), Ok(1.0));
    }

    #[test]
    fn invalid_or_overflowing_ranges_fail_without_saturation() {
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

    #[test]
    fn repeated_restarts_preserve_exact_boundary_values() {
        let mut timeline = linear(0.0, 1.0, 0, 100);
        for step in 1..=20 {
            let sample = Duration::from_millis(step * 5);
            let expected = timeline.value(sample).expect("finite sampled value");
            timeline = timeline
                .restart_from(
                    sample,
                    step as f64,
                    Duration::from_millis(100),
                    TimingFunction::Linear,
                )
                .expect("finite restart")
                .expect("non-zero restart duration");
            assert_eq!(timeline.value(sample), Ok(expected));
        }
    }
}
