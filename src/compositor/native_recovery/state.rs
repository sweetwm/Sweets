use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use calloop::RegistrationToken;

const MAX_RECOVERY_RETRIES: u8 = 1;

#[derive(Default)]
pub(in crate::compositor) struct NativeRecovery {
    generation: u64,
    phase: RecoveryPhase,
    timer: Option<(u64, RegistrationToken)>,
}

#[derive(Default)]
enum RecoveryPhase {
    #[default]
    Idle,
    WaitingForOutput,
    WaitingForPresentation(RecoveryRound),
}

struct RecoveryRound {
    generation: u64,
    pending_outputs: BTreeSet<String>,
    output_count: usize,
    retries: u8,
    modeset_rejected: bool,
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
    pub(in crate::compositor) fn wait_for_output(&mut self) {
        self.phase = RecoveryPhase::WaitingForOutput;
    }

    pub(in crate::compositor) fn waiting_for_output(&self) -> bool {
        matches!(self.phase, RecoveryPhase::WaitingForOutput)
    }

    pub(super) fn begin(&mut self, outputs: impl IntoIterator<Item = String>) -> Option<u64> {
        self.generation = self.generation.wrapping_add(1).max(1);
        let pending_outputs = outputs.into_iter().collect::<BTreeSet<_>>();
        if pending_outputs.is_empty() {
            self.phase = RecoveryPhase::Idle;
            return None;
        }
        let generation = self.generation;
        let output_count = pending_outputs.len();
        self.phase = RecoveryPhase::WaitingForPresentation(RecoveryRound {
            generation,
            pending_outputs,
            output_count,
            retries: 0,
            modeset_rejected: false,
            started_at: Instant::now(),
        });
        Some(generation)
    }

    pub(super) fn pending_outputs(&self, generation: u64) -> Vec<String> {
        match &self.phase {
            RecoveryPhase::WaitingForPresentation(round) if round.generation == generation => {
                round.pending_outputs.iter().cloned().collect()
            }
            _ => Vec::new(),
        }
    }

    pub(in crate::compositor) fn defer_rejected_modeset(&mut self, output: &str) -> Option<u64> {
        let RecoveryPhase::WaitingForPresentation(round) = &mut self.phase else {
            return None;
        };
        if round.retries != 0 || !round.pending_outputs.contains(output) {
            return None;
        }
        round.modeset_rejected = true;
        Some(round.generation)
    }

    pub(in crate::compositor) fn waiting_to_retry_modeset(&self) -> bool {
        matches!(&self.phase, RecoveryPhase::WaitingForPresentation(round) if round.modeset_rejected)
    }

    pub(super) fn presented(&mut self, output: &str) -> Option<RecoverySummary> {
        let RecoveryPhase::WaitingForPresentation(round) = &mut self.phase else {
            return None;
        };
        if !round.pending_outputs.remove(output) || !round.pending_outputs.is_empty() {
            return None;
        }
        let summary = RecoverySummary {
            outputs: round.output_count,
            retries: round.retries,
            elapsed: round.started_at.elapsed(),
        };
        self.phase = RecoveryPhase::Idle;
        Some(summary)
    }

    pub(super) fn timeout(
        &mut self,
        generation: u64,
        powered_outputs: &BTreeSet<String>,
    ) -> TimeoutDecision {
        let RecoveryPhase::WaitingForPresentation(round) = &mut self.phase else {
            return TimeoutDecision::Stale;
        };
        if round.generation != generation {
            return TimeoutDecision::Stale;
        }
        round.modeset_rejected = false;
        round
            .pending_outputs
            .retain(|output| powered_outputs.contains(output));
        if round.pending_outputs.is_empty() {
            let summary = RecoverySummary {
                outputs: round.output_count,
                retries: round.retries,
                elapsed: round.started_at.elapsed(),
            };
            self.phase = RecoveryPhase::Idle;
            return TimeoutDecision::Complete(summary);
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
        self.phase = RecoveryPhase::Idle;
        TimeoutDecision::Failed { outputs, attempts }
    }

    pub(super) fn clear_round(&mut self) {
        self.phase = RecoveryPhase::Idle;
    }

    pub(super) fn set_timer(&mut self, generation: u64, token: RegistrationToken) {
        self.timer = Some((generation, token));
    }

    pub(super) fn has_timer(&self) -> bool {
        self.timer.is_some()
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
    fn rejected_modeset_uses_the_single_recovery_retry() {
        let mut recovery = NativeRecovery::default();
        let powered = BTreeSet::from(["HDMI-A-1".to_owned(), "HDMI-A-2".to_owned()]);
        let generation = recovery.begin(powered.clone()).expect("recovery round");
        assert_eq!(
            recovery.defer_rejected_modeset("HDMI-A-2"),
            Some(generation)
        );
        assert!(recovery.presented("HDMI-A-1").is_none());
        assert!(recovery.waiting_to_retry_modeset());
        assert!(matches!(
            recovery.timeout(generation, &powered),
            TimeoutDecision::Retry { outputs, attempt: 1, .. } if outputs == ["HDMI-A-2"]
        ));
        assert!(!recovery.waiting_to_retry_modeset());
        assert_eq!(recovery.defer_rejected_modeset("HDMI-A-2"), None);
        assert!(matches!(
            recovery.timeout(generation, &powered),
            TimeoutDecision::Failed { attempts: 2, .. }
        ));
    }

    #[test]
    fn recovery_waits_for_an_output_before_tracking_its_first_flip() {
        let mut recovery = NativeRecovery::default();
        let previous = recovery.begin(["DP-1".to_owned()]).expect("previous round");
        recovery.clear_round();
        recovery.wait_for_output();

        assert!(matches!(
            recovery.timeout(previous, &BTreeSet::new()),
            TimeoutDecision::Stale
        ));
        assert!(recovery.waiting_for_output());

        recovery
            .begin(["DP-2".to_owned()])
            .expect("returning output");

        assert!(!recovery.waiting_for_output());
        let summary = recovery.presented("DP-2").expect("first returning flip");
        assert_eq!(summary.outputs, 1);
    }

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
