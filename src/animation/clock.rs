use std::{fmt, time::Duration};

const MAX_ANIMATION_OUTPUTS: usize = 32;

/// One immutable predicted presentation sample for one output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AnimationFrame {
    sample: Duration,
}

impl AnimationFrame {
    pub(crate) const fn new(sample: Duration) -> Self {
        Self { sample }
    }

    pub(crate) const fn sample(self) -> Duration {
        self.sample
    }
}

/// Construction failure for a frozen per-output frame set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum AnimationFrameSetError {
    EmptyOutput,
    DuplicateOutput(String),
    TooManyOutputs,
}

impl fmt::Display for AnimationFrameSetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOutput => formatter.write_str("animation output name must not be empty"),
            Self::DuplicateOutput(output) => {
                write!(
                    formatter,
                    "duplicate animation output sample for `{output}`"
                )
            }
            Self::TooManyOutputs => write!(
                formatter,
                "animation frame set exceeds the {MAX_ANIMATION_OUTPUTS}-output limit"
            ),
        }
    }
}

/// One render batch's immutable, independently predicted output samples.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AnimationFrameSet {
    generation: u64,
    observed_at: Duration,
    outputs: Vec<(Box<str>, AnimationFrame)>,
}

impl AnimationFrameSet {
    pub(crate) fn new(
        generation: u64,
        observed_at: Duration,
        outputs: impl IntoIterator<Item = (String, Duration)>,
    ) -> Result<Self, AnimationFrameSetError> {
        let mut retained: Vec<(Box<str>, AnimationFrame)> = Vec::new();
        for (output, sample) in outputs {
            if retained.len() == MAX_ANIMATION_OUTPUTS {
                return Err(AnimationFrameSetError::TooManyOutputs);
            }
            if output.is_empty() {
                return Err(AnimationFrameSetError::EmptyOutput);
            }
            if retained.iter().any(|(known, _)| known.as_ref() == output) {
                return Err(AnimationFrameSetError::DuplicateOutput(output));
            }
            retained.push((output.into_boxed_str(), AnimationFrame::new(sample)));
        }
        Ok(Self {
            generation,
            observed_at,
            outputs: retained,
        })
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) const fn observed_at(&self) -> Duration {
        self.observed_at
    }

    pub(crate) fn frame(&self, output: &str) -> AnimationFrame {
        self.outputs
            .iter()
            .find_map(|(known, frame)| (known.as_ref() == output).then_some(*frame))
            .unwrap_or_else(|| AnimationFrame::new(self.observed_at))
    }

    pub(crate) fn output_count(&self) -> usize {
        self.outputs.len()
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

    use super::{AnimationFrameSet, AnimationFrameSetError, MAX_ANIMATION_OUTPUTS, TestClock};

    #[test]
    fn retains_independent_output_predictions_and_a_shared_fallback() {
        let observed = Duration::from_millis(100);
        let frames = AnimationFrameSet::new(
            7,
            observed,
            [
                ("DP-1".to_owned(), Duration::from_millis(116)),
                ("DP-2".to_owned(), Duration::from_millis(107)),
            ],
        )
        .expect("test frame set is valid");
        assert_eq!(frames.generation(), 7);
        assert_eq!(frames.observed_at(), observed);
        assert_eq!(frames.output_count(), 2);
        assert_eq!(frames.frame("DP-1").sample(), Duration::from_millis(116));
        assert_eq!(frames.frame("DP-2").sample(), Duration::from_millis(107));
        assert_eq!(frames.frame("missing").sample(), observed);
    }

    #[test]
    fn rejects_ambiguous_output_keys() {
        assert_eq!(
            AnimationFrameSet::new(1, Duration::ZERO, [(String::new(), Duration::ZERO)]),
            Err(AnimationFrameSetError::EmptyOutput)
        );
        assert_eq!(
            AnimationFrameSet::new(
                1,
                Duration::ZERO,
                [
                    ("DP-1".to_owned(), Duration::ZERO),
                    ("DP-1".to_owned(), Duration::from_millis(1)),
                ],
            ),
            Err(AnimationFrameSetError::DuplicateOutput("DP-1".to_owned()))
        );
        let too_many =
            (0..=MAX_ANIMATION_OUTPUTS).map(|index| (format!("output-{index}"), Duration::ZERO));
        assert_eq!(
            AnimationFrameSet::new(1, Duration::ZERO, too_many),
            Err(AnimationFrameSetError::TooManyOutputs)
        );
    }

    #[test]
    fn deterministic_test_clock_never_sleeps() {
        let mut clock = TestClock::at(Duration::from_millis(20));
        clock.advance(Duration::from_millis(5));
        assert_eq!(clock.now(), Duration::from_millis(25));
    }
}
