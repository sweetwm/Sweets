use super::{FrameFailures, FrameOutcome, OutputFrame, RenderState, State};
use crate::compositor::{ResultContext, RuntimeError};

impl State {
    pub(in crate::compositor) fn render_nested_output(&mut self) -> Result<(), RuntimeError> {
        let backend = self
            .backend
            .nested_mut()
            .ok_or_else(|| RuntimeError::message("native backend cannot render a nested frame"))?;
        // a redraw already queued by winit can arrive after power-off
        if !backend.is_powered() {
            return Ok(());
        }
        let output = backend.output().clone();
        if self.animation_profile_enabled() {
            self.retain_animation_profile_outputs(&[output.name()]);
        }
        let now = crate::frame::monotonic_now();
        let target = self.output_frame_target(&output, now);
        self.prepare_frame_round(
            now,
            &[(output.clone(), target, target)],
            &[output.name()],
            true,
        );
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let mode = self.display_mode();
        let backend = self
            .backend
            .nested_mut()
            .ok_or_else(|| RuntimeError::message("native backend cannot render a nested frame"))?;
        let status = match backend.render(&surfaces, &cursor, mode) {
            Ok(status) => status,
            Err(error) => {
                self.settle_visual_presentation();
                return Err(error).context("rendering the nested output");
            }
        };
        let callback_time = backend.elapsed();
        let failures = FrameFailures {
            resize: status.resize_failed,
            opening: status.opening_failed,
            closing: status.closing_failed,
        };
        let mut frames = [OutputFrame {
            output: &output,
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
            resources: status.animation_resources,
        }];
        self.accept_frame_round(now, callback_time, failures, &mut frames);
        Ok(())
    }
}
