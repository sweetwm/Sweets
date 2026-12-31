use smithay::output::Output;

use super::{FrameFailures, FrameOutcome, OutputFrame, RenderState, State};
use crate::{
    backend::Backend,
    compositor::{ResultContext, RuntimeError},
};

impl State {
    /// renders the selected outputs before accepting any sample from the round
    pub(in crate::compositor) fn render_headless_outputs(
        &mut self,
        only_output: Option<&Output>,
    ) -> Result<(), RuntimeError> {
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
        let power = self.backend.output_power_states();
        let targets = outputs
            .into_iter()
            .filter(|(output, _)| {
                only_output.is_none_or(|selected| selected == output)
                    && power
                        .iter()
                        .any(|(name, powered)| *powered && *name == output.name())
            })
            .map(|(output, _)| {
                let target = self.output_frame_target(&output, now);
                (output, target, target)
            })
            .collect::<Vec<_>>();
        if targets.is_empty() {
            return Ok(());
        }
        let ready_outputs = targets
            .iter()
            .map(|(output, _, _)| output.name())
            .collect::<Vec<_>>();
        self.prepare_frame_round(now, &targets, &ready_outputs, only_output.is_none());
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let mode = self.display_mode();
        let Backend::Headless(backend) = &mut self.backend else {
            return Ok(());
        };
        let mut rendered = Vec::with_capacity(targets.len());
        for (output, _, _) in &targets {
            match backend.render(&output.name(), &surfaces, &cursor, mode) {
                Ok(status) => rendered.push((output, status)),
                Err(error) => {
                    self.settle_visual_presentation();
                    return Err(error).context("rendering headless outputs");
                }
            }
        }
        let callback_time = self.backend.elapsed();
        let failures = FrameFailures {
            resize: rendered.iter().any(|(_, status)| status.resize_failed),
            opening: rendered.iter().any(|(_, status)| status.opening_failed),
            closing: rendered.iter().any(|(_, status)| status.closing_failed),
        };
        let mut frames = rendered
            .iter()
            .map(|(output, status)| OutputFrame {
                output,
                outcome: if status.submitted {
                    FrameOutcome::Presented {
                        at: status.presented_at.unwrap_or(now),
                        sequence: status.presentation_sequence,
                    }
                } else {
                    FrameOutcome::NoDamage
                },
                state: status.states.as_ref().map(RenderState::Composited),
                secure_presented: status.secure_presented,
                resources: Some(status.animation_resources),
            })
            .collect::<Vec<_>>();
        self.accept_frame_round(now, callback_time, failures, &mut frames);
        Ok(())
    }
}
