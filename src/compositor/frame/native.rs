use smithay::output::Output;
use sweets_ipc::TearingFallback;

use super::{FrameFailures, FrameOutcome, OutputFrame, RenderState, State};
use crate::{
    backend::{Backend, NativeRenderStatus, NativeRenderTarget},
    compositor::{ResultContext, RuntimeError},
    rendering::{DisplayMode, TearingIntent},
};

impl State {
    fn tearing_intent(&self, output: &Output, fullscreen: bool) -> (TearingIntent, bool, bool) {
        let Backend::Native(backend) = &self.backend else {
            return (
                TearingIntent::blocked(TearingFallback::Unsupported),
                false,
                false,
            );
        };
        let (backend_gate, allow, bypass) = backend.output_tearing_gate(output);
        let name = output.name();
        let fallback = backend_gate.or_else(|| {
            if self.display_mode() != DisplayMode::Normal
                || self.fullscreen_tearing_transition(&name)
            {
                Some(TearingFallback::Transition)
            } else if !fullscreen {
                Some(TearingFallback::NoFullscreenWindow)
            } else if self.external_capture_on_output(&name)
                || self.capture_copy_pending_on_output(&name)
            {
                Some(TearingFallback::Capture)
            } else {
                None
            }
        });
        let candidate = (allow && fullscreen)
            .then(|| {
                self.fullscreen_tearing_candidate(
                    &name,
                    self.active_config.current().window_rules(),
                )
            })
            .flatten();
        let fallback = fallback.or_else(|| match &candidate {
            None => Some(TearingFallback::NoFullscreenWindow),
            Some(candidate) if self.fullscreen_tearing_fifo(output, candidate) => {
                Some(TearingFallback::Fifo)
            }
            Some(_) => None,
        });
        let mut intent = TearingIntent {
            candidate,
            fallback,
        };
        intent.check_hint();
        (intent, allow, bypass)
    }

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
        // a delayed output keeps its accepted geometry. A commit deadline
        // released for a future refresh makes this round synchronized
        let tearing_enabled =
            matches!(&self.backend, Backend::Native(backend) if backend.has_tearing_opt_in());
        let fullscreen_outputs = if tearing_enabled {
            self.primary_scanout_candidate_outputs()
        } else {
            Vec::new()
        };
        let mut ready_outputs = Vec::new();
        let mut targets = Vec::new();
        for (output, _) in outputs {
            if only_output.is_some_and(|selected| selected != &output) {
                continue;
            }
            let ready = matches!(&self.backend, Backend::Native(backend) if backend.output_render_ready(&output));
            let (async_candidate, allow, bypass) = if tearing_enabled {
                let (intent, allow, bypass) =
                    self.tearing_intent(&output, fullscreen_outputs.contains(&output.name()));
                (intent.fallback.is_none(), allow, bypass)
            } else {
                (false, false, false)
            };
            let target = if ready && bypass && async_candidate {
                self.bypass_output_render_deadline(&output);
                now
            } else {
                if ready && !self.output_render_due(&output, now) {
                    continue;
                }
                self.output_frame_target(&output, now)
            };
            let commit_target = if async_candidate || (allow && !ready) {
                now
            } else {
                target
            };
            if ready {
                ready_outputs.push(output.name());
            }
            targets.push((output, target, commit_target));
        }
        if targets.is_empty() {
            return Ok(NativeRenderStatus::default());
        }
        self.prepare_frame_round(now, &targets, &ready_outputs, only_output.is_none());
        // a round without a ready output only marks the waiting ones due again, so it needs no scene
        let surfaces = if ready_outputs.is_empty() {
            Vec::new()
        } else {
            self.scene_elements(crate::capture::ScenePurpose::Display)
        };
        let cursor = self.cursor_snapshot();
        let mode = self.display_mode();
        let fullscreen_outputs = self.primary_scanout_candidate_outputs();
        let selected_outputs = targets
            .into_iter()
            .map(|(output, _, commit_target)| {
                let fullscreen = fullscreen_outputs.contains(&output.name());
                let mut tearing = if tearing_enabled {
                    self.tearing_intent(&output, fullscreen).0
                } else {
                    TearingIntent::blocked(TearingFallback::Disabled)
                };
                if commit_target > now && tearing.fallback.is_none() {
                    tearing.fallback = Some(TearingFallback::Transition);
                }
                NativeRenderTarget {
                    output,
                    fullscreen,
                    tearing,
                }
            })
            .collect::<Vec<_>>();
        let backend = self
            .backend
            .native_mut()
            .ok_or_else(|| RuntimeError::message("nested backend cannot render a native frame"))?;
        let (status, error) = backend.render(&selected_outputs, &surfaces, &cursor, mode);
        let modeset_error = match error {
            Some(error) if error.rejected_modeset_output().is_none() => {
                self.settle_visual_presentation();
                return Err(error).context("rendering native outputs");
            }
            error => error,
        };
        let callback_time = backend.elapsed();
        if status.session_deactivated {
            self.settle_visual_presentation();
            self.suspend_native_session_policy();
            return Ok(status);
        }
        for (output, tearing) in &status.tearing {
            self.observe_output_tearing(output, tearing);
        }
        let failures = FrameFailures {
            resize: status.resize_failed,
            opening: status.opening_failed,
            closing: status.closing_failed,
        };
        let mut frames = status
            .queued_outputs
            .iter()
            .map(|output| {
                let async_flip = status
                    .tearing
                    .iter()
                    .find(|(candidate, _)| candidate == output)
                    .and_then(|(_, observation)| observation.submission)
                    .is_some_and(|submission| {
                        submission.accepted
                            == smithay::backend::drm::compositor::PresentationMode::Asynchronous
                    });
                (output, FrameOutcome::Queued { async_flip })
            })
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
        if let Some(error) = modeset_error {
            self.settle_visual_presentation();
            return Err(error).context("rendering native outputs");
        }
        Ok(status)
    }
}
