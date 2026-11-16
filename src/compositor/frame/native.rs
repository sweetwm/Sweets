use smithay::output::Output;

use super::{FrameFailures, FrameOutcome, OutputFrame, RenderState, State};
use crate::{
    backend::{Backend, NativeRenderStatus},
    compositor::{ResultContext, RuntimeError},
};

impl State {
    pub(in crate::compositor) fn render_native_outputs(
        &mut self,
        only_output: Option<&Output>,
    ) -> Result<NativeRenderStatus, RuntimeError> {
        let now = crate::frame::monotonic_now();
        let outputs = self.backend.outputs();
        if self.animation_profile_enabled() {
            self.retain_animation_profile_outputs(
                &outputs
                    .iter()
                    .map(|(output, _)| output.name())
                    .collect::<Vec<_>>(),
            );
        }
        // select before sampling so a delayed output keeps its accepted geometry
        let targets = outputs.into_iter()
            .filter(|(output, _)| only_output.is_none_or(|selected| selected == output))
            .filter_map(|(output, _)| {
                let ready = matches!(&self.backend, Backend::Native(backend) if backend.output_render_ready(&output));
                if ready && !self.output_render_due(&output, now) { return None; }
                let target = self.output_frame_target(&output, now);
                Some((output, target))
            }).collect::<Vec<_>>();
        if targets.is_empty() {
            return Ok(NativeRenderStatus::default());
        }
        let selected_outputs = targets
            .iter()
            .map(|(output, _)| output.clone())
            .collect::<Vec<_>>();
        let ready_outputs = targets.iter().filter(|(output, _)| {
            matches!(&self.backend, Backend::Native(backend) if backend.output_render_ready(output))
        }).map(|(output, _)| output.name()).collect::<Vec<_>>();
        self.prepare_frame_round(now, &targets, &ready_outputs);
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let secure_scene = self.is_session_locked();
        let fullscreen_outputs = self.primary_scanout_candidate_outputs();
        let backend = self
            .backend
            .native_mut()
            .ok_or_else(|| RuntimeError::message("nested backend cannot render a native frame"))?;
        let status = match backend.render(
            &selected_outputs,
            &surfaces,
            &cursor,
            secure_scene,
            &fullscreen_outputs,
        ) {
            Ok(status) => status,
            Err(error) => {
                self.settle_visual_presentation();
                return Err(error).context("rendering native outputs");
            }
        };
        let callback_time = backend.elapsed();
        if status.session_deactivated {
            self.settle_visual_presentation();
            self.suspend_native_session_policy();
            return Ok(status);
        }
        let failures = FrameFailures {
            resize: status.resize_failed,
            opening: status.opening_failed,
            closing: status.closing_failed,
        };
        let mut frames = status
            .queued_outputs
            .iter()
            .map(|output| (output, FrameOutcome::Queued))
            .chain(
                status
                    .no_damage_outputs
                    .iter()
                    .map(|output| (output, FrameOutcome::NoDamage)),
            )
            .map(|(output, outcome)| OutputFrame {
                output,
                outcome,
                state: status
                    .frame_states
                    .iter()
                    .find(|frame| frame.output == *output)
                    .map(|frame| RenderState::Native {
                        states: &frame.states,
                        render_feedback: &frame.dmabuf_feedback.render,
                        scanout_feedback: &frame.dmabuf_feedback.scanout,
                    }),
                secure_presented: false, // DRM completion confirms secure presentation later.
                resources: status
                    .animation_resources
                    .iter()
                    .find_map(|(candidate, resources)| (candidate == output).then_some(*resources)),
            })
            .collect::<Vec<_>>();
        self.accept_frame_round(now, callback_time, failures, &mut frames);
        Ok(status)
    }
}
