use std::{fmt, time::Duration};

use super::bezier::CubicBezier;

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
    timing: CubicBezier,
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
        if !source.is_finite() || !target.is_finite() {
            return Err(TimelineError::NonFiniteEndpoint);
        }
        if !(target - source).is_finite() {
            return Err(TimelineError::NonFiniteRange);
        }
        Ok(Some(Self {
            source,
            target,
            start,
            duration: Duration::from_millis(u64::from(spec.duration().milliseconds())),
            timing: CubicBezier::from_config(spec.curve()),
        }))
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

    fn linear(source: f64, target: f64, start_ms: u64, duration_ms: u64) -> Timeline {
        let animations = configured(&format!(
            "sweets.animations({{ enabled = true, window_move = {{ duration = {duration_ms}, curve = 'linear' }} }})"
        ));
        Timeline::from_config(
            animations.enabled(),
            source,
            target,
            Duration::from_millis(start_ms),
            animations.window_move(),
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
    fn configured_linear_curve_interpolates_in_both_directions() {
        let forward = linear(10.0, 20.0, 100, 200);
        assert_eq!(forward.value(Duration::from_millis(100)), Ok(10.0));
        assert_eq!(forward.value(Duration::from_millis(200)), Ok(15.0));
        let quarter = forward
            .value(Duration::from_millis(150))
            .expect("finite sample");
        assert!((quarter - 12.5).abs() < 1.0e-5);
        assert_eq!(forward.value(Duration::from_millis(300)), Ok(20.0));
        assert_eq!(forward.value(Duration::from_secs(100)), Ok(20.0));

        let reverse = linear(20.0, -20.0, 0, 100);
        let quarter = reverse
            .value(Duration::from_millis(25))
            .expect("finite sample");
        assert!((quarter - 10.0).abs() < 1.0e-5);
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
        let animations = configured(
            "sweets.animations({ enabled = true, window_move = { duration = 100, curve = { 0.2, 4, 0.8, 4 } } })",
        );
        let timeline = Timeline::from_config(
            animations.enabled(),
            0.0,
            1.0,
            Duration::ZERO,
            animations.window_move(),
        )
        .expect("valid timeline")
        .expect("non-zero duration");
        let sample = Duration::from_millis(50);
        assert!(timeline.value(sample).expect("finite sample") > 1.0);
        assert_eq!(timeline.bounded_value(sample), Ok(1.0));
        assert_eq!(timeline.value(Duration::from_millis(100)), Ok(1.0));
    }

    #[test]
    fn nonfinite_and_overflowing_ranges_are_rejected() {
        let animations =
            configured("sweets.animations({ enabled = true, window_move = { duration = 100 } })");
        assert_eq!(
            Timeline::from_config(
                animations.enabled(),
                f64::NAN,
                1.0,
                Duration::ZERO,
                animations.window_move(),
            ),
            Err(TimelineError::NonFiniteEndpoint)
        );
        assert_eq!(
            Timeline::from_config(
                animations.enabled(),
                -f64::MAX,
                f64::MAX,
                Duration::ZERO,
                animations.window_move(),
            ),
            Err(TimelineError::NonFiniteRange)
        );
    }
}
