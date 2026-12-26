mod state;

use std::{collections::BTreeSet, time::Duration};

use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use tracing::{error, info, warn};

pub(super) use self::state::NativeRecovery;
use self::state::TimeoutDecision;
use super::{RuntimeError, State};

const PRESENTATION_TIMEOUT: Duration = Duration::from_secs(1);

impl State {
    pub(super) fn begin_native_recovery(
        &mut self,
        outputs: Vec<String>,
        loop_handle: &LoopHandle<'static, State>,
    ) -> Option<u64> {
        self.cancel_native_recovery(loop_handle);
        self.native_recovery.begin(outputs)
    }

    pub(super) fn arm_native_recovery(
        &mut self,
        generation: u64,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        let outputs = self.native_recovery.pending_outputs(generation);
        if outputs.is_empty() || self.native_recovery.has_timer() {
            return;
        }
        let timer_loop_handle = loop_handle.clone();
        match loop_handle.insert_source(
            Timer::from_duration(PRESENTATION_TIMEOUT),
            move |_, _, state| {
                state.handle_native_recovery_timeout(generation, &timer_loop_handle);
                TimeoutAction::Drop
            },
        ) {
            Ok(token) => {
                self.native_recovery.set_timer(generation, token);
                info!(
                    generation,
                    outputs = ?outputs,
                    timeout_ms = PRESENTATION_TIMEOUT.as_millis(),
                    "waiting for every powered output to present after native session resume"
                );
            }
            Err(error) => {
                error!(%error, "could not register native session recovery deadline");
                self.native_recovery.clear_round();
                self.fatal_error = Some(RuntimeError::with_source(
                    "registering native session recovery deadline",
                    calloop::Error::from(error),
                ));
            }
        }
    }

    pub(super) fn cancel_native_recovery(&mut self, loop_handle: &LoopHandle<'static, State>) {
        if let Some(token) = self.native_recovery.take_timer() {
            loop_handle.remove(token);
        }
        self.native_recovery.clear_round();
    }

    pub(super) fn confirm_native_recovery_presentation(
        &mut self,
        output: &str,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        let Some(summary) = self.native_recovery.presented(output) else {
            return;
        };
        if let Some(token) = self.native_recovery.take_timer() {
            loop_handle.remove(token);
        }
        info!(
            outputs = summary.outputs,
            retries = summary.retries,
            elapsed_ms = summary.elapsed.as_millis(),
            "confirmed native session recovery by completed page flips"
        );
    }

    fn handle_native_recovery_timeout(
        &mut self,
        generation: u64,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        self.native_recovery.expire_timer(generation);
        if !self.backend.rendering_active() {
            self.native_recovery.clear_round();
            self.suspend_native_session_policy();
            return;
        }
        let powered_outputs = self
            .backend
            .output_power_states()
            .into_iter()
            .filter_map(|(name, powered)| powered.then_some(name))
            .collect::<BTreeSet<_>>();
        let was_waiting_to_retry = self.native_recovery.waiting_to_retry_modeset();
        match self.native_recovery.timeout(generation, &powered_outputs) {
            TimeoutDecision::Stale => {}
            TimeoutDecision::Complete(summary) => {
                info!(
                    outputs = summary.outputs,
                    retries = summary.retries,
                    elapsed_ms = summary.elapsed.as_millis(),
                    "native recovery targets were removed or powered off before presentation"
                );
                if was_waiting_to_retry {
                    self.request_redraw();
                }
            }
            TimeoutDecision::Retry {
                generation,
                outputs,
                attempt,
            } => self.retry_native_recovery(generation, outputs, attempt, loop_handle),
            TimeoutDecision::Failed { .. } if self.session_left_during_recovery() => {}
            TimeoutDecision::Failed { outputs, attempts } => {
                error!(
                    ?outputs,
                    attempts, "native outputs did not present after bounded session recovery"
                );
                self.fatal_error = Some(RuntimeError::message(
                    "native outputs did not present after bounded session recovery",
                ));
            }
        }
    }

    fn retry_native_recovery(
        &mut self,
        generation: u64,
        outputs: Vec<String>,
        attempt: u8,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        warn!(
            generation,
            attempt,
            ?outputs,
            "retrying stalled native session recovery with fresh DRM state"
        );
        if !self.reset_native_recovery_outputs(&outputs)
            || !self.queue_native_recovery_retry(&outputs, loop_handle)
        {
            return;
        }
        self.arm_native_recovery(generation, loop_handle);
    }

    fn reset_native_recovery_outputs(&mut self, outputs: &[String]) -> bool {
        let recovered = match self
            .backend
            .native_mut()
            .map(|backend| backend.retry_session_recovery_outputs(outputs))
        {
            Some(Ok(recovered)) => recovered,
            Some(Err(_)) if self.session_left_during_recovery() => return false,
            Some(Err(error)) => {
                error!(%error, ?outputs, "failed to reset stalled native outputs");
                self.native_recovery.clear_round();
                self.fatal_error = Some(RuntimeError::with_source(
                    "resetting stalled native outputs",
                    error,
                ));
                return false;
            }
            None => {
                self.fail_native_recovery("native recovery lost its native backend");
                return false;
            }
        };
        if recovered == outputs {
            return true;
        }
        error!(
            requested = ?outputs,
            recovered = ?recovered,
            "native recovery targets changed before their retry"
        );
        self.fail_native_recovery("native recovery targets changed before their retry");
        false
    }

    fn queue_native_recovery_retry(
        &mut self,
        outputs: &[String],
        loop_handle: &LoopHandle<'static, State>,
    ) -> bool {
        let status = match self.render_native_outputs_with_queue_recovery(None, loop_handle) {
            Ok(status) => status,
            Err(_) if self.session_left_during_recovery() => return false,
            Err(error) => {
                error!(%error, "native redraw during session recovery retry failed");
                self.native_recovery.clear_round();
                self.fatal_error = Some(error);
                return false;
            }
        };
        if status.session_deactivated {
            self.native_recovery.clear_round();
            return false;
        }
        let queued = status
            .queued_outputs
            .iter()
            .map(|output| output.name())
            .collect::<BTreeSet<_>>();
        let retrying = status
            .queue_retry_outputs
            .iter()
            .map(|output| output.name())
            .collect::<BTreeSet<_>>();
        if outputs
            .iter()
            .all(|output| queued.contains(output) || retrying.contains(output))
        {
            return true;
        }
        error!(
            requested = ?outputs,
            queued = ?queued,
            retrying = ?retrying,
            "native recovery retry did not queue every stalled output"
        );
        self.fail_native_recovery("native recovery retry did not queue every stalled output");
        false
    }

    /// ends the round when its failure only means that another VT took DRM. The pause event
    /// can arrive after an expired timer, and the next activation starts a new round
    fn session_left_during_recovery(&mut self) -> bool {
        let left = self
            .backend
            .native_mut()
            .is_some_and(crate::backend::NativeBackend::pause_if_access_lost);
        if left {
            info!("another VT took DRM during session recovery; waiting for the next activation");
            self.native_recovery.clear_round();
            self.suspend_native_session_policy();
        }
        left
    }

    fn fail_native_recovery(&mut self, message: &'static str) {
        self.native_recovery.clear_round();
        self.fatal_error = Some(RuntimeError::message(message));
    }
}
