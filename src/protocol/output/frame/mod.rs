use std::time::Duration;

use smithay::output::Output;
use sweets_ipc::{FrameClockSnapshot as IpcFrameClockSnapshot, OutputId, PrimaryPlane};

use super::State;
use crate::{
    frame::{FrameClock, FrameCycleKind, PlaneAssignment},
    shell::SceneSurface,
};

mod callbacks;
mod deadline;
#[cfg(test)]
mod tests;
pub(crate) use deadline::RenderTimerUpdate;
mod unfocused;

pub(in crate::protocol) use unfocused::RenderUnfocusedPacing;
pub(crate) use unfocused::RenderUnfocusedTimerUpdate;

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
    deadline: crate::frame::RenderDeadline,
    render_timer_armed: bool,
    render_timer_generation: u64,
    pending_render_timer_update: Option<RenderTimerUpdate>,
    mode: Option<smithay::output::Mode>,
    active: bool,
    timer_armed: bool,
    timer_generation: u64,
    pending_timer_update: Option<FrameTimerUpdate>,
    submissions: u64,
    presentations: u64,
    last_planes: Option<PlaneAssignment>,
    direct_scanout_frames: u64,
    estimated_cycles: u64,
    callbacks_sent: u64,
    fifo_barriers_signaled: u64,
    commit_timers_signaled: u64,
    tearing: sweets_ipc::TearingFrameSnapshot,
    awaiting_synchronized_completion: bool,
}

impl OutputFrameState {
    pub(in crate::protocol) fn new(output: &Output) -> Self {
        Self {
            clock: FrameClock::new(refresh_millihertz(output)),
            deadline: crate::frame::RenderDeadline::default(),
            render_timer_armed: false,
            render_timer_generation: 0,
            pending_render_timer_update: None,
            mode: output.current_mode(),
            active: true,
            timer_armed: false,
            timer_generation: 0,
            pending_timer_update: None,
            submissions: 0,
            presentations: 0,
            last_planes: None,
            direct_scanout_frames: 0,
            estimated_cycles: 0,
            callbacks_sent: 0,
            fifo_barriers_signaled: 0,
            commit_timers_signaled: 0,
            tearing: sweets_ipc::TearingFrameSnapshot::default(),
            awaiting_synchronized_completion: false,
        }
    }

    pub(in crate::protocol) fn update_mode(&mut self, output: &Output) {
        let mode_changed = self.mode != output.current_mode();
        self.mode = output.current_mode();
        let previous = self.clock.refresh_interval();
        self.clock.set_refresh(refresh_millihertz(output));
        if mode_changed || self.clock.refresh_interval() != previous {
            self.clock.reset_timing();
            self.clear_tearing_frames();
            self.cancel_timer(&output.name());
            self.cancel_render_timer(&output.name());
            self.deadline.reset();
        }
    }

    fn set_adaptive_sync(&mut self, output_name: &str, enabled: bool) {
        if self.clock.adaptive_sync() == enabled {
            return;
        }
        self.clock.set_adaptive_sync(enabled);
        self.cancel_timer(output_name);
        self.cancel_render_timer(output_name);
        self.deadline.reset();
    }

    fn set_active(&mut self, output_name: &str, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.clock.reset_timing();
        self.cancel_render_timer(output_name);
        self.deadline.reset();
        if !active {
            self.clear_tearing_frames();
            self.cancel_timer(output_name);
        }
    }

    fn clear_tearing_frames(&mut self) {
        self.tearing = sweets_ipc::TearingFrameSnapshot::default();
        self.awaiting_synchronized_completion = false;
    }

    fn submitted(&mut self, output_name: &str, now: Duration, async_flip: bool) {
        self.cancel_timer(output_name);
        self.deadline.submitted();
        self.cancel_render_timer(output_name);
        self.submissions = self.submissions.saturating_add(1);
        if async_flip && !self.awaiting_synchronized_completion {
            self.clock.reset_timing();
            self.awaiting_synchronized_completion = true;
        }
        if self.awaiting_synchronized_completion {
            self.clock.submitted_without_phase(now);
        } else {
            self.clock.submitted(now);
        }
    }

    fn presented(
        &mut self,
        output_name: &str,
        at: Duration,
        sequence: Option<u64>,
        planes: Option<PlaneAssignment>,
        async_flip: bool,
    ) -> bool {
        let signal_fifo = !async_flip && self.awaiting_synchronized_completion;
        if !async_flip {
            self.awaiting_synchronized_completion = false;
            self.tearing.recovery_pending = false;
            if self.deadline.presented(at, self.clock.refresh_interval()) {
                tracing::debug!(
                    output = output_name,
                    "native frame missed its predicted vblank"
                );
            }
            self.clock.presented(at, sequence);
        }
        self.presentations = self.presentations.saturating_add(1);
        if let Some(planes) = planes {
            self.last_planes = Some(planes);
            if planes.primary == PrimaryPlane::DirectScanout {
                self.direct_scanout_frames = self.direct_scanout_frames.saturating_add(1);
            }
            self.tearing.completed = Some(if async_flip {
                self.tearing.async_completions = self.tearing.async_completions.saturating_add(1);
                sweets_ipc::PresentationMode::Asynchronous
            } else {
                sweets_ipc::PresentationMode::Synchronized
            });
        }
        signal_fifo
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
        let clock = self.clock.snapshot();
        IpcFrameClockSnapshot {
            output: OutputId(output.name()),
            active: self.active,
            adaptive_sync: clock.adaptive_sync,
            max_render_time_ns: self.deadline.budget.map(nanos),
            effective_render_time_ns: self
                .active
                .then(|| self.deadline.effective_budget(&self.clock))
                .flatten()
                .map(nanos),
            render_deadline_status: self.deadline_status(),
            render_deadline_ns: self.deadline.start().map(nanos),
            delayed_frames: self.deadline.delayed_frames,
            render_deadline_misses: self.deadline.misses,
            refresh_interval_ns: nanos(clock.refresh_interval),
            last_submitted_ns: clock.last_submitted.map(nanos),
            last_presented_ns: clock.last_presented.map(nanos),
            last_presentation_sequence: clock.last_presentation_sequence,
            next_presentation_ns: nanos(self.target(now)),
            callback_sequence: clock.callback_sequence,
            submissions: self.submissions,
            presentations: self.presentations,
            primary_plane: self.last_planes.map(|planes| planes.primary),
            cursor_plane: self.last_planes.and_then(|planes| planes.cursor),
            direct_scanout_frames: self.last_planes.map(|_| self.direct_scanout_frames),
            estimated_cycles: self.estimated_cycles,
            callbacks_sent: self.callbacks_sent,
            fifo_barriers_signaled: self.fifo_barriers_signaled,
            commit_timers_signaled: self.commit_timers_signaled,
            tearing: self.tearing.clone(),
        }
    }
}

impl State {
    pub(crate) fn output_frame_target(&self, output: &Output, now: Duration) -> Duration {
        self.outputs
            .iter()
            .find(|registered| registered.output == *output)
            .map_or(now, |registered| registered.frame.target(now))
    }

    pub(crate) fn observe_output_tearing(
        &mut self,
        output: &Output,
        observation: &crate::backend::TearingObservation,
    ) {
        let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        else {
            return;
        };
        use smithay::backend::drm::compositor::PresentationMode;
        use sweets_ipc::TearingFallback;
        let snapshot = &mut registered.frame.tearing;
        snapshot.candidate = observation.candidate;
        snapshot.rule = observation.rule;
        snapshot.client_hint_async = observation.client_hint_async;
        snapshot.fallback = observation.fallback;
        let Some(submission) = observation.submission else {
            return;
        };
        let mode = |value| match value {
            PresentationMode::Synchronized => sweets_ipc::PresentationMode::Synchronized,
            PresentationMode::Asynchronous => sweets_ipc::PresentationMode::Asynchronous,
        };
        snapshot.recovery_pending |= matches!(
            observation.fallback,
            Some(
                TearingFallback::Recovery
                    | TearingFallback::TestRejected
                    | TearingFallback::CommitRejected
            )
        );
        snapshot.requested = Some(mode(submission.requested));
        snapshot.submitted = Some(mode(submission.accepted));
        if submission.accepted == PresentationMode::Asynchronous {
            snapshot.async_submissions = snapshot.async_submissions.saturating_add(1);
        } else if submission.requested == PresentationMode::Asynchronous {
            snapshot.synchronized_fallbacks = snapshot.synchronized_fallbacks.saturating_add(1);
        }
        match observation.fallback {
            Some(TearingFallback::TestRejected) => {
                snapshot.rejected_tests = snapshot.rejected_tests.saturating_add(1);
            }
            Some(TearingFallback::CommitRejected) => {
                snapshot.rejected_commits = snapshot.rejected_commits.saturating_add(1);
            }
            _ => {}
        }
    }

    pub(crate) fn output_frame_submitted(
        &mut self,
        output: &Output,
        now: Duration,
        async_flip: bool,
    ) {
        let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        else {
            return;
        };
        registered.frame.submitted(&output.name(), now, async_flip);
        self.frame_diagnostics
            .record_cycle(FrameCycleKind::Submitted);
        if !registered.frame.awaiting_synchronized_completion {
            self.signal_output_fifo(output);
        }
    }

    pub(crate) fn output_frame_presented(
        &mut self,
        output: &Output,
        at: Duration,
        sequence: Option<u64>,
        planes: Option<PlaneAssignment>,
        async_flip: bool,
    ) {
        let name = output.name();
        let needs_next_frame =
            self.drag_scroll_paces_output(&name) || self.overlay_fade_paces_output(&name);
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            let signal_fifo = registered
                .frame
                .presented(&name, at, sequence, planes, async_flip);
            if needs_next_frame {
                registered.frame.schedule_no_damage(&name, at);
            }
            self.frame_diagnostics.record_output_presentation(&name);
            if signal_fifo {
                self.signal_output_fifo(output);
            }
        }
    }

    pub(crate) fn output_frame_no_damage(
        &mut self,
        output: &Output,
        scene: &[SceneSurface],
        now: Duration,
    ) {
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.cancel_render_timer(&output.name());
        }
        if !self.output_has_pending_callbacks(output, scene)
            && !self.has_fifo_barrier_for_output(output)
            && !self.drag_scroll_paces_output(&output.name())
            && !self.overlay_fade_paces_output(&output.name())
            && !self.shell.resize_transaction_paces_output(&output.name())
            && !self.shell.window_move_paces_output(&output.name())
            && !self.shell.window_resize_paces_output(&output.name())
            && !self.shell.window_close_paces_output(&output.name())
            && !self.shell.workspace_transition_paces_output(&output.name())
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

    fn frame_snapshot_for_output(
        &self,
        output: &Output,
        frame: &OutputFrameState,
        now: Duration,
    ) -> IpcFrameClockSnapshot {
        let mut snapshot = frame.snapshot(output, now);
        if snapshot.tearing.candidate.is_some_and(|window| {
            !self
                .shell
                .owns_fullscreen_window(&snapshot.output.0, window)
        }) {
            snapshot.tearing.candidate = None;
            snapshot.tearing.rule = None;
            snapshot.tearing.client_hint_async = None;
        }
        snapshot
    }

    /// how many frames an output has drawn, or `None` while it is switched off
    pub(crate) fn drawn_frames(&self, output_name: &str) -> Option<u64> {
        self.outputs
            .iter()
            .find(|registered| registered.output.name() == output_name)
            .filter(|registered| registered.frame.is_active())
            .map(|registered| registered.frame.submissions)
    }

    pub(crate) fn frame_clock_snapshots(&self, now: Duration) -> Vec<IpcFrameClockSnapshot> {
        self.outputs
            .iter()
            .map(|registered| {
                self.frame_snapshot_for_output(&registered.output, &registered.frame, now)
            })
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
            .map(|registered| {
                self.frame_snapshot_for_output(&registered.output, &registered.frame, now)
            })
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
        self.send_frame_callbacks(&output, &self.scene_surfaces(), callback_time);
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
        self.send_frame_callbacks(&output, &self.scene_surfaces(), callback_time);
    }
}

fn nanos(value: Duration) -> u64 {
    value.as_nanos().min(u64::MAX as u128) as u64
}

fn refresh_millihertz(output: &Output) -> i32 {
    output.current_mode().map_or(0, |mode| mode.refresh)
}
