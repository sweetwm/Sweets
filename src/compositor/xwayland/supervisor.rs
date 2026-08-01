use std::time::Duration;

const INITIAL_RESTART_DELAY: Duration = Duration::from_millis(250);
const MAX_RESTART_DELAY: Duration = Duration::from_secs(4);
pub(super) const MAX_CONSECUTIVE_FAILURES: u8 = 6;
pub(super) const STABLE_GENERATION_AGE: Duration = Duration::from_secs(30);
pub(super) const PAUSED_RESTART_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FailureDisposition {
    RestartAfter(Duration),
    Exhausted,
}

#[derive(Default)]
pub(super) struct RestartPolicy {
    consecutive_failures: u8,
}

impl RestartPolicy {
    pub(super) fn record_failure(&mut self) -> FailureDisposition {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
            return FailureDisposition::Exhausted;
        }
        let exponent = u32::from(self.consecutive_failures.saturating_sub(1));
        let multiplier = 1_u32.checked_shl(exponent).unwrap_or(u32::MAX);
        FailureDisposition::RestartAfter(
            INITIAL_RESTART_DELAY
                .saturating_mul(multiplier)
                .min(MAX_RESTART_DELAY),
        )
    }

    pub(super) fn mark_stable(&mut self) {
        self.consecutive_failures = 0;
    }

    pub(super) fn consecutive_failures(&self) -> u8 {
        self.consecutive_failures
    }
}

#[cfg(test)]
mod tests {
    use super::{FailureDisposition, RestartPolicy};
    use std::time::Duration;

    #[test]
    fn restart_backoff_is_bounded_and_stability_resets_the_window() {
        let mut policy = RestartPolicy::default();
        for delay in [250, 500, 1_000, 2_000, 4_000] {
            assert_eq!(
                policy.record_failure(),
                FailureDisposition::RestartAfter(Duration::from_millis(delay))
            );
        }
        assert_eq!(policy.record_failure(), FailureDisposition::Exhausted);
        assert_eq!(policy.consecutive_failures(), 6);

        policy.mark_stable();
        assert_eq!(policy.consecutive_failures(), 0);
        assert_eq!(
            policy.record_failure(),
            FailureDisposition::RestartAfter(Duration::from_millis(250))
        );
    }
}
