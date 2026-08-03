use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use calloop::RegistrationToken;

const MAX_RECOVERY_RETRIES: u8 = 1;

#[derive(Default)]
pub(in crate::compositor) struct NativeRecovery {
    generation: u64,
    round: Option<RecoveryRound>,
    timer: Option<(u64, RegistrationToken)>,
}

struct RecoveryRound {
    generation: u64,
    pending_outputs: BTreeSet<String>,
    output_count: usize,
    retries: u8,
    started_at: Instant,
}

pub(super) struct RecoverySummary {
    pub(super) outputs: usize,
    pub(super) retries: u8,
    pub(super) elapsed: Duration,
}

pub(super) enum TimeoutDecision {
    Stale,
    Complete(RecoverySummary),
    Retry {
        generation: u64,
        outputs: Vec<String>,
        attempt: u8,
    },
    Failed {
        outputs: Vec<String>,
        attempts: u8,
    },
}

impl NativeRecovery {
    pub(super) fn begin(&mut self, outputs: impl IntoIterator<Item = String>) -> Option<u64> {
        self.generation = self.generation.wrapping_add(1).max(1);
        let pending_outputs = outputs.into_iter().collect::<BTreeSet<_>>();
        if pending_outputs.is_empty() {
            self.round = None;
            return None;
        }
        let generation = self.generation;
        let output_count = pending_outputs.len();
        self.round = Some(RecoveryRound {
            generation,
            pending_outputs,
            output_count,
            retries: 0,
            started_at: Instant::now(),
        });
        Some(generation)
    }

    pub(super) fn pending_outputs(&self, generation: u64) -> Vec<String> {
        self.round
            .as_ref()
            .filter(|round| round.generation == generation)
            .map(|round| round.pending_outputs.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(super) fn presented(&mut self, output: &str) -> Option<RecoverySummary> {
        let round = self.round.as_mut()?;
        if !round.pending_outputs.remove(output) || !round.pending_outputs.is_empty() {
            return None;
        }
        let round = self.round.take().expect("the active recovery round exists");
        Some(RecoverySummary {
            outputs: round.output_count,
            retries: round.retries,
            elapsed: round.started_at.elapsed(),
        })
    }

    pub(super) fn timeout(
        &mut self,
        generation: u64,
        powered_outputs: &BTreeSet<String>,
    ) -> TimeoutDecision {
        let Some(round) = self
            .round
            .as_mut()
            .filter(|round| round.generation == generation)
        else {
            return TimeoutDecision::Stale;
        };
        round
            .pending_outputs
            .retain(|output| powered_outputs.contains(output));
        if round.pending_outputs.is_empty() {
            let round = self.round.take().expect("the active recovery round exists");
            return TimeoutDecision::Complete(RecoverySummary {
                outputs: round.output_count,
                retries: round.retries,
                elapsed: round.started_at.elapsed(),
            });
        }
        let outputs = round.pending_outputs.iter().cloned().collect::<Vec<_>>();
        if round.retries < MAX_RECOVERY_RETRIES {
            round.retries += 1;
            return TimeoutDecision::Retry {
                generation,
                outputs,
                attempt: round.retries,
            };
        }
        let attempts = round.retries + 1;
        self.round = None;
        TimeoutDecision::Failed { outputs, attempts }
    }

    pub(super) fn clear_round(&mut self) {
        self.round = None;
    }

    pub(super) fn set_timer(&mut self, generation: u64, token: RegistrationToken) {
        self.timer = Some((generation, token));
    }

    pub(super) fn take_timer(&mut self) -> Option<RegistrationToken> {
        self.timer.take().map(|(_, token)| token)
    }

    pub(super) fn expire_timer(&mut self, generation: u64) {
        if self
            .timer
            .as_ref()
            .is_some_and(|(timer_generation, _)| *timer_generation == generation)
        {
            self.timer = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{NativeRecovery, TimeoutDecision};

    #[test]
    fn recovery_completes_only_after_every_output_presented() {
        let mut recovery = NativeRecovery::default();
        let generation = recovery
            .begin(["DP-1".to_owned(), "DP-2".to_owned()])
            .expect("recovery generation");

        assert!(recovery.presented("DP-1").is_none());
        assert_eq!(recovery.pending_outputs(generation), ["DP-2"]);
        assert!(recovery.presented("DP-2").is_some());
        assert!(recovery.pending_outputs(generation).is_empty());
    }

    #[test]
    fn recovery_retries_once_then_fails_with_the_stalled_output() {
        let mut recovery = NativeRecovery::default();
        let generation = recovery
            .begin(["DP-1".to_owned(), "DP-2".to_owned()])
            .expect("recovery generation");
        assert!(recovery.presented("DP-1").is_none());
        let powered = BTreeSet::from(["DP-1".to_owned(), "DP-2".to_owned()]);

        match recovery.timeout(generation, &powered) {
            TimeoutDecision::Retry {
                outputs, attempt, ..
            } => {
                assert_eq!(outputs, ["DP-2"]);
                assert_eq!(attempt, 1);
            }
            _ => panic!("first timeout must retry"),
        }
        match recovery.timeout(generation, &powered) {
            TimeoutDecision::Failed { outputs, attempts } => {
                assert_eq!(outputs, ["DP-2"]);
                assert_eq!(attempts, 2);
            }
            _ => panic!("second timeout must fail"),
        }
    }

    #[test]
    fn powered_off_output_no_longer_blocks_recovery() {
        let mut recovery = NativeRecovery::default();
        let generation = recovery
            .begin(["DP-2".to_owned()])
            .expect("recovery generation");

        assert!(matches!(
            recovery.timeout(generation, &BTreeSet::new()),
            TimeoutDecision::Complete(_)
        ));
    }
}
