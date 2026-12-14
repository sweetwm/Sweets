use std::time::{Duration, Instant};

use smithay::output::Output;
use sweets_ipc::RenderDeadlineStatus;

use super::{OutputFrameState, State};

pub(crate) enum RenderTimerUpdate {
    Schedule {
        output_name: String,
        output: smithay::output::WeakOutput,
        generation: u64,
        deadline: Instant,
    },
    Cancel {
        output_name: String,
    },
}

impl OutputFrameState {
    pub(super) fn cancel_render_timer(&mut self, output_name: &str) {
        self.deadline.cancel();
        if self.render_timer_armed {
            self.render_timer_armed = false;
            self.render_timer_generation = self.render_timer_generation.wrapping_add(1);
            self.pending_render_timer_update = Some(RenderTimerUpdate::Cancel {
                output_name: output_name.to_owned(),
            });
        }
    }

    fn render_due(&mut self, output: &Output, now: Duration) -> bool {
        if !self.active {
            return false;
        }
        let Some(plan) = self.deadline.plan(&self.clock, now) else {
            return true;
        };
        if now >= plan.start {
            return true;
        }
        if !self.render_timer_armed {
            self.render_timer_generation = self.render_timer_generation.wrapping_add(1);
            self.render_timer_armed = true;
            self.pending_render_timer_update = Some(RenderTimerUpdate::Schedule {
                output_name: output.name(),
                output: output.downgrade(),
                generation: self.render_timer_generation,
                deadline: Instant::now() + plan.start.saturating_sub(now),
            });
        }
        false
    }

    pub(super) fn deadline_status(&self) -> RenderDeadlineStatus {
        if self.deadline.budget.is_none() {
            RenderDeadlineStatus::Disabled
        } else if !self.deadline.native {
            RenderDeadlineStatus::UnsupportedBackend
        } else if !self.active {
            RenderDeadlineStatus::Inactive
        } else if self.clock.adaptive_sync() {
            RenderDeadlineStatus::AdaptiveSync
        } else {
            RenderDeadlineStatus::Enabled
        }
    }
}

impl State {
    pub(crate) fn sync_output_render_deadlines(
        &mut self,
        snapshot: &[crate::backend::OutputHeadSnapshot],
        native: bool,
    ) {
        for registered in &mut self.outputs {
            let name = registered.output.name();
            let head = snapshot.iter().find(|head| head.name == name);
            let budget = head
                .and_then(|head| head.max_render_time)
                .map(|budget| Duration::from_millis(u64::from(budget.milliseconds())));
            let frame = &mut registered.frame;
            if !native {
                frame.tearing.fallback = Some(if head.is_some_and(|head| head.allow_tearing) {
                    sweets_ipc::TearingFallback::Unsupported
                } else {
                    sweets_ipc::TearingFallback::Disabled
                });
            }
            if frame.deadline.budget != budget || frame.deadline.native != native {
                frame.cancel_render_timer(&name);
                frame.deadline.budget = budget;
                frame.deadline.native = native;
                tracing::debug!(output = name, requested_ms = budget.map(|value| value.as_millis()), effective_ns = frame.deadline.effective_budget(&frame.clock).map(|value| value.as_nanos()), status = ?frame.deadline_status(), "updated render deadline policy");
            }
        }
    }

    pub(crate) fn bypass_output_render_deadline(&mut self, output: &Output) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.cancel_render_timer(&output.name());
        }
    }

    pub(crate) fn output_render_due(&mut self, output: &Output, now: Duration) -> bool {
        self.outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
            .is_none_or(|registered| registered.frame.render_due(output, now))
    }

    pub(crate) fn take_render_timer_updates(&mut self) -> Vec<RenderTimerUpdate> {
        self.outputs
            .iter_mut()
            .filter_map(|registered| registered.frame.pending_render_timer_update.take())
            .collect()
    }

    pub(crate) fn handle_render_timer(
        &mut self,
        output: &smithay::output::WeakOutput,
        generation: u64,
        failed: bool,
    ) -> Option<Output> {
        let output = output.upgrade()?;
        let frame = &mut self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == output)?
            .frame;
        if !frame.active || !frame.render_timer_armed || frame.render_timer_generation != generation
        {
            return None;
        }
        frame.render_timer_armed = false;
        if failed {
            frame.deadline.permit_immediate();
        }
        Some(output)
    }
}
