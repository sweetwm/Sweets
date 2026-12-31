mod headless;
mod native;
mod nested;

use std::time::Duration;

use smithay::{
    backend::renderer::element::RenderElementStates, output::Output,
    wayland::dmabuf::DmabufFeedback,
};

use crate::{protocol::FinishedScene, rendering::AnimationSnapshotStats};

use super::State;

/// only outputs that actually rendered enter the acceptance chain
struct OutputFrame<'a> {
    output: &'a Output,
    outcome: FrameOutcome,
    state: Option<RenderState<'a>>,
    secure_presented: bool,
    resources: Option<AnimationSnapshotStats>,
}

#[derive(Clone, Copy)]
enum FrameOutcome {
    Queued { async_flip: bool },
    Presented { at: Duration, sequence: Option<u64> },
    NoDamage,
}

impl FrameOutcome {
    fn submitted(self) -> bool {
        !matches!(self, Self::NoDamage)
    }
}

enum RenderState<'a> {
    Composited(&'a RenderElementStates),
    Native {
        states: &'a RenderElementStates,
        render_feedback: &'a DmabufFeedback,
        scanout_feedback: &'a DmabufFeedback,
    },
}

/// snapshot failures invalidate that family's samples across the whole round
#[derive(Default)]
struct FrameFailures {
    resize: bool,
    opening: bool,
    closing: bool,
}

impl State {
    fn prepare_frame_round(
        &mut self,
        now: Duration,
        output_targets: &[(Output, Duration, Duration)],
        ready_outputs: &[String],
        every_output: bool,
    ) {
        self.refresh_geometry_motion_pacing();
        self.advance_drag_scroll(now, ready_outputs);
        if !ready_outputs.is_empty() && self.prepare_overlay_frame(now) {
            self.request_notify_overlay_renders();
        }
        self.prepare_window_relayout_frame(now, ready_outputs);
        self.prepare_border_frame(now);
        for (output, target, commit_target) in output_targets {
            let name = output.name();
            self.prepare_output_timing(output, *commit_target, every_output);
            if !ready_outputs.contains(&name) {
                continue;
            }
            self.prepare_window_move_frame(&name, *target);
            self.prepare_window_open_frame(&name, *target);
            self.prepare_window_close_frame(&name, *target);
            self.prepare_workspace_transition_frame(&name, *target);
            self.prepare_layer_frame(&name, *target);
        }
        // Timing can apply a covering commit and change the visible fullscreen state.
        self.prepare_opacity_frame(now);
    }

    fn accept_frame_round(
        &mut self,
        now: Duration,
        callback_time: Duration,
        failures: FrameFailures,
        frames: &mut [OutputFrame<'_>],
    ) {
        // preserve render order within each group, as the native backend does
        frames.sort_by_key(|frame| !frame.outcome.submitted());
        // A submission can apply FIFO commits inline, after its peers have already rendered.
        for frame in frames.iter().take_while(|frame| frame.outcome.submitted()) {
            if let Some(RenderState::Native { states, .. } | RenderState::Composited(states)) =
                &frame.state
            {
                self.record_output_render_submission(frame.output, states);
            }
        }
        self.settle_frame_failures(&failures);
        if !frames.is_empty() && self.accept_border_frame() {
            self.request_redraw();
        }
        if !frames.is_empty() && self.accept_opacity_frame() {
            self.request_redraw();
        }
        for frame in frames.iter() {
            if self.accept_window_relayout_frame(&frame.output.name()) {
                self.request_redraw();
            }
        }
        let mut fallbacks =
            u64::from(failures.resize) + u64::from(failures.opening) + u64::from(failures.closing);
        let mut scene = None;
        for frame in frames.iter() {
            if self.accept_output_samples(frame.output, &failures) {
                scene = None;
            }
            self.finish_output_frame(frame, now, callback_time, &mut scene);
            self.record_animation_profile(
                &frame.output.name(),
                frame.outcome.submitted(),
                std::mem::take(&mut fallbacks),
                frame.resources,
            );
        }
        self.refresh_on_demand_adaptive_sync();
        // Materialization may release a queued capture. Every geometry owner
        // must first accept the pixels all outputs just rendered
        if !failures.resize {
            for frame in frames {
                if self.materialize_window_resize_frame(&frame.output.name()) {
                    self.request_redraw();
                }
            }
        }
    }

    fn settle_frame_failures(&mut self, failures: &FrameFailures) {
        if failures.resize || failures.opening {
            self.settle_window_relayout();
            self.settle_window_open_fades();
            if failures.opening {
                self.settle_special_workspace_transition();
            }
            self.resume_queued_resize_transaction();
            self.request_redraw();
        }
        if failures.closing {
            self.settle_window_close_fades();
            if self.settle_layer_close_transitions() {
                tracing::debug!("settled a layer close animation: its image was unavailable");
            }
            self.request_redraw();
        }
    }

    /// returns whether this may have changed the scene
    fn accept_output_samples(&mut self, output: &Output, failures: &FrameFailures) -> bool {
        let name = output.name();
        // a finished overview can also leave without a sample
        let overview = self.overview_presented();
        let mut accepted = self.accept_window_move_frame(&name);
        accepted |= !failures.opening && self.accept_window_open_frame(&name);
        accepted |= !failures.closing && self.accept_window_close_frame(&name);
        accepted |= self.accept_workspace_transition_frame(&name);
        accepted |= self.accept_layer_frame(&name);
        if accepted || self.overlay_fade_paces_output(&name) {
            self.request_redraw();
        }
        accepted || overview
    }

    fn finish_output_frame(
        &mut self,
        frame: &OutputFrame<'_>,
        now: Duration,
        callback_time: Duration,
        scene: &mut Option<FinishedScene>,
    ) {
        let output = frame.output;
        if frame.secure_presented {
            self.session_lock_output_presented(output);
            *scene = None;
        }
        match &frame.state {
            Some(RenderState::Native {
                states,
                render_feedback,
                scanout_feedback,
            }) => {
                let scene = self.finished_scene(scene);
                self.apply_output_render_state(
                    output,
                    scene,
                    states,
                    render_feedback,
                    scanout_feedback,
                );
            }
            Some(RenderState::Composited(states)) => {
                self.update_output_primary_state(output, self.finished_scene(scene), states);
            }
            None => {}
        }
        if frame.outcome.submitted() {
            // this releases FIFO clients and can synchronously apply commits
            let async_flip = matches!(frame.outcome, FrameOutcome::Queued { async_flip: true });
            self.output_frame_submitted(output, now, async_flip);
            if let FrameOutcome::Presented { at, sequence } = frame.outcome {
                self.output_frame_presented(output, at, sequence, None, false);
            }
            // callback visibility must observe any commits applied above
            let scene = self.finished_scene(scene);
            self.send_frame_callbacks(output, scene, callback_time);
        } else {
            let scene = self.finished_scene(scene);
            self.output_frame_no_damage(output, scene, now);
        }
    }
}
