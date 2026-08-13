use std::time::Duration;

use smithay::output::Output;
use sweets_ipc::{FrameClockSnapshot as IpcFrameClockSnapshot, OutputId};

use super::State;
use crate::frame::{FrameClock, FrameCycleKind};

mod callbacks;

#[derive(Clone, Debug)]
pub(crate) enum FrameTimerUpdate {
    Schedule {
        output_name: String,
        generation: u64,
        delay: Duration,
    },
    Cancel {
        output_name: String,
    },
}

pub(in crate::protocol) struct OutputFrameState {
    clock: FrameClock,
    active: bool,
    timer_armed: bool,
    timer_generation: u64,
    pending_timer_update: Option<FrameTimerUpdate>,
    submissions: u64,
    presentations: u64,
    estimated_cycles: u64,
    callbacks_sent: u64,
    fifo_barriers_signaled: u64,
    commit_timers_signaled: u64,
}

impl OutputFrameState {
    pub(in crate::protocol) fn new(output: &Output) -> Self {
        Self {
            clock: FrameClock::new(refresh_millihertz(output)),
            active: true,
            timer_armed: false,
            timer_generation: 0,
            pending_timer_update: None,
            submissions: 0,
            presentations: 0,
            estimated_cycles: 0,
            callbacks_sent: 0,
            fifo_barriers_signaled: 0,
            commit_timers_signaled: 0,
        }
    }

    pub(in crate::protocol) fn update_mode(&mut self, output: &Output) {
        let previous = self.clock.refresh_interval();
        self.clock.set_refresh(refresh_millihertz(output));
        if self.clock.refresh_interval() != previous {
            self.cancel_timer(&output.name());
        }
    }

    fn set_adaptive_sync(&mut self, output_name: &str, enabled: bool) {
        if self.clock.adaptive_sync() == enabled {
            return;
        }
        self.clock.set_adaptive_sync(enabled);
        self.cancel_timer(output_name);
    }

    fn set_active(&mut self, output_name: &str, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.clock.reset_timing();
        if !active {
            self.cancel_timer(output_name);
        }
    }

    fn submitted(&mut self, output_name: &str, now: Duration) -> u64 {
        self.cancel_timer(output_name);
        self.submissions = self.submissions.saturating_add(1);
        self.clock.submitted(now)
    }

    fn presented(&mut self, at: Duration, sequence: Option<u64>) {
        self.presentations = self.presentations.saturating_add(1);
        self.clock.presented(at, sequence);
    }

    fn schedule_no_damage(&mut self, output_name: &str, now: Duration) {
        if !self.active || self.timer_armed {
            return;
        }
        self.timer_generation = self.timer_generation.wrapping_add(1);
        self.timer_armed = true;
        self.pending_timer_update = Some(FrameTimerUpdate::Schedule {
            output_name: output_name.to_owned(),
            generation: self.timer_generation,
            delay: self.clock.delay_until_next_presentation(now),
        });
    }

    fn timer_fired(&mut self, generation: u64) -> bool {
        if !self.active || !self.timer_armed || self.timer_generation != generation {
            return false;
        }
        self.timer_armed = false;
        self.clock.estimated_vblank();
        self.estimated_cycles = self.estimated_cycles.saturating_add(1);
        true
    }

    fn timer_failed(&mut self, generation: u64) -> bool {
        self.timer_fired(generation)
    }

    fn cancel_timer(&mut self, output_name: &str) {
        if !self.timer_armed {
            return;
        }
        self.timer_armed = false;
        self.timer_generation = self.timer_generation.wrapping_add(1);
        self.pending_timer_update = Some(FrameTimerUpdate::Cancel {
            output_name: output_name.to_owned(),
        });
    }

    fn target(&self, now: Duration) -> Duration {
        self.clock.next_presentation_time(now)
    }

    pub(in crate::protocol) fn refresh_interval(&self) -> Duration {
        self.clock.refresh_interval()
    }

    fn callback_sequence(&self) -> u64 {
        self.clock.callback_sequence()
    }

    pub(in crate::protocol) fn is_active(&self) -> bool {
        self.active
    }

    fn snapshot(&self, output: &Output, now: Duration) -> IpcFrameClockSnapshot {
        let clock = self.clock.snapshot(now);
        IpcFrameClockSnapshot {
            output: OutputId(output.name()),
            active: self.active,
            adaptive_sync: clock.adaptive_sync,
            refresh_interval_ns: nanos(clock.refresh_interval),
            last_submitted_ns: clock.last_submitted.map(nanos),
            last_presented_ns: clock.last_presented.map(nanos),
            last_presentation_sequence: clock.last_presentation_sequence,
            next_presentation_ns: nanos(clock.next_presentation),
            callback_sequence: clock.callback_sequence,
            submissions: self.submissions,
            presentations: self.presentations,
            estimated_cycles: self.estimated_cycles,
            callbacks_sent: self.callbacks_sent,
            fifo_barriers_signaled: self.fifo_barriers_signaled,
            commit_timers_signaled: self.commit_timers_signaled,
        }
    }
}

impl State {
    pub(crate) fn freeze_animation_frames(
        &mut self,
        now: Duration,
    ) -> crate::animation::AnimationFrameSet {
        let outputs = self
            .outputs
            .iter()
            .filter(|registered| registered.frame.is_active())
            .map(|registered| (registered.output.name(), registered.frame.target(now)))
            .collect();
        self.shell.freeze_animation_frames(now, outputs)
    }

    pub(crate) fn output_frame_submitted(&mut self, output: &Output, now: Duration) {
        let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        else {
            return;
        };
        registered.frame.submitted(&output.name(), now);
        self.frame_diagnostics
            .record_cycle(FrameCycleKind::Submitted);
        self.signal_output_fifo(output);
    }

    pub(crate) fn output_frame_presented(
        &mut self,
        output: &Output,
        at: Duration,
        sequence: Option<u64>,
    ) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.presented(at, sequence);
            self.frame_diagnostics
                .record_output_presentation(&output.name());
        }
    }

    pub(crate) fn output_frame_no_damage(&mut self, output: &Output, now: Duration) {
        let animation_demand = self.shell.animation_output_has_demand(&output.name());
        let animation_recovery = crate::animation::animation_continuation(
            crate::animation::AnimationFrameEvent::NoDamage,
            animation_demand,
        ) == crate::animation::AnimationContinuation::ArmRecovery;
        if !self.output_has_pending_callbacks(output)
            && !self.has_fifo_barrier_for_output(output)
            && !self.shell.resize_transaction_paces_output(&output.name())
            && !animation_recovery
        {
            return;
        }
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.schedule_no_damage(&output.name(), now);
        }
    }

    pub(crate) fn set_output_frame_active(&mut self, output_name: &str, active: bool) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output.name() == output_name)
        {
            registered.frame.set_active(output_name, active);
        }
    }

    pub(crate) fn sync_output_adaptive_sync(
        &mut self,
        snapshot: &[crate::backend::OutputHeadSnapshot],
    ) {
        for registered in &mut self.outputs {
            let enabled = snapshot
                .iter()
                .find(|output| output.name == registered.output.name())
                .is_some_and(|output| output.adaptive_sync);
            registered
                .frame
                .set_adaptive_sync(&registered.output.name(), enabled);
        }
    }

    pub(crate) fn set_all_output_frames_active(&mut self, active: bool) {
        for registered in &mut self.outputs {
            let output_name = registered.output.name();
            registered.frame.set_active(&output_name, active);
        }
    }

    pub(crate) fn take_frame_timer_updates(&mut self) -> Vec<FrameTimerUpdate> {
        self.outputs
            .iter_mut()
            .filter_map(|registered| registered.frame.pending_timer_update.take())
            .collect()
    }

    pub(crate) fn frame_output_names(&self) -> Vec<String> {
        self.outputs
            .iter()
            .map(|registered| registered.output.name())
            .collect()
    }

    pub(crate) fn active_frame_output_names(&self) -> Vec<String> {
        self.outputs
            .iter()
            .filter(|registered| registered.frame.is_active())
            .map(|registered| registered.output.name())
            .collect()
    }

    pub(crate) fn frame_clock_snapshots(&self, now: Duration) -> Vec<IpcFrameClockSnapshot> {
        self.outputs
            .iter()
            .map(|registered| registered.frame.snapshot(&registered.output, now))
            .collect()
    }

    pub(crate) fn frame_clock_snapshot(
        &self,
        output_name: &str,
        now: Duration,
    ) -> Option<IpcFrameClockSnapshot> {
        self.outputs
            .iter()
            .find(|registered| registered.output.name() == output_name)
            .map(|registered| registered.frame.snapshot(&registered.output, now))
    }

    pub(in crate::protocol) fn record_output_fifo_barriers(&mut self, output: &Output, count: u64) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.fifo_barriers_signaled = registered
                .frame
                .fifo_barriers_signaled
                .saturating_add(count);
        }
    }

    pub(in crate::protocol) fn record_output_commit_timers(&mut self, output: &Output, count: u64) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.commit_timers_signaled = registered
                .frame
                .commit_timers_signaled
                .saturating_add(count);
        }
    }

    pub(crate) fn handle_frame_timer(
        &mut self,
        output_name: &str,
        generation: u64,
        callback_time: Duration,
    ) {
        let Some(output) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output.name() == output_name)
            .and_then(|registered| {
                registered
                    .frame
                    .timer_fired(generation)
                    .then(|| registered.output.clone())
            })
        else {
            return;
        };
        self.signal_output_fifo(&output);
        self.frame_diagnostics
            .record_cycle(FrameCycleKind::Estimated);
        self.send_frame_callbacks(&output, callback_time);
        if self.shell.animation_output_has_demand(output_name) {
            self.request_redraw();
        }
    }

    pub(crate) fn handle_frame_timer_failure(
        &mut self,
        output_name: &str,
        generation: u64,
        callback_time: Duration,
    ) {
        let Some(output) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output.name() == output_name)
            .and_then(|registered| {
                registered
                    .frame
                    .timer_failed(generation)
                    .then(|| registered.output.clone())
            })
        else {
            return;
        };
        self.signal_output_fifo(&output);
        self.frame_diagnostics
            .record_cycle(FrameCycleKind::Estimated);
        self.send_frame_callbacks(&output, callback_time);
        if self.shell.animation_output_has_demand(output_name) {
            self.request_redraw();
        }
    }
}

fn nanos(value: Duration) -> u64 {
    value.as_nanos().min(u64::MAX as u128) as u64
}

fn refresh_millihertz(output: &Output) -> i32 {
    output.current_mode().map_or(0, |mode| mode.refresh)
}
