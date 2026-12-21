use std::time::Instant;

use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf, drm::compositor::Submission, renderer::gles::GlesMapping,
    },
    output::Output,
    reexports::drm::control::crtc,
};
use sweets_ipc::{TearingFallback, WindowId};
use tracing::{info, trace, warn};

use super::{
    NativeBackend, NativeBackendError,
    gpu::SurfaceDmabufFeedback,
    output::{FrameCompletion, OutputRenderState, RenderOutcome},
};
use crate::{
    capture::{
        CaptureBuffer, CaptureDamageTracker, CaptureDmaConfig, CaptureOutcome, CaptureTarget,
    },
    rendering::CaptureRenderError,
};
use crate::{rendering::CursorSnapshot, shell::SceneElement};

#[derive(Default)]
pub(crate) struct NativeRenderStatus {
    pub(crate) queued_outputs: Vec<Output>,
    pub(crate) queue_retry_outputs: Vec<Output>,
    pub(crate) no_damage_outputs: Vec<Output>,
    pub(crate) tearing: Vec<(Output, TearingObservation)>,
    pub(crate) frame_states: Vec<NativeFrameState>,
    pub(crate) output_count: usize,
    pub(crate) queued_count: usize,
    pub(crate) deferred_count: usize,
    pub(crate) queue_retry_count: usize,
    pub(crate) no_damage_count: usize,
    pub(crate) powered_off_count: usize,
    pub(crate) session_deactivated: bool,
    pub(crate) resize_failed: bool,
    pub(crate) opening_failed: bool,
    pub(crate) closing_failed: bool,
    pub(crate) animation_resources: Vec<(Output, crate::rendering::AnimationSnapshotStats)>,
}

pub(crate) struct NativeRenderTarget {
    pub(crate) output: Output,
    pub(crate) fullscreen: bool,
    pub(crate) tearing: crate::rendering::TearingIntent,
}

pub(crate) struct TearingObservation {
    pub(crate) candidate: Option<WindowId>,
    pub(crate) rule: Option<bool>,
    pub(crate) client_hint_async: Option<bool>,
    pub(crate) fallback: Option<TearingFallback>,
    pub(crate) submission: Option<Submission>,
}

pub(crate) struct NativeFrameState {
    pub(crate) output: Output,
    pub(crate) states: smithay::backend::renderer::element::RenderElementStates,
    pub(crate) dmabuf_feedback: SurfaceDmabufFeedback,
}

impl NativeBackend {
    pub(crate) fn replace_render_config(
        &mut self,
        config: sweets_config::NativeRenderConfig,
    ) -> bool {
        if self.render_config == config {
            return false;
        }
        self.render_config = config;
        for device in self.devices.values_mut() {
            device.replace_render_config(config);
        }
        true
    }

    pub(crate) fn permit_due_queue_retries(&mut self, now: Instant) -> bool {
        let mut due = false;
        for output in self
            .devices
            .values_mut()
            .flat_map(|device| device.outputs_mut())
        {
            due |= output.permit_queue_retry(now);
        }
        due
    }

    pub(crate) fn next_queue_retry_deadline(&self) -> Option<Instant> {
        self.devices
            .values()
            .flat_map(|device| device.outputs())
            .filter_map(|output| output.queue_retry_deadline())
            .min()
    }

    pub(crate) fn output_render_ready(&self, output: &Output) -> bool {
        self.rendering_active()
            && self.devices.values().any(|device| {
                device
                    .outputs()
                    .any(|native| native.output() == output && native.render_ready())
            })
    }

    pub(crate) fn has_tearing_opt_in(&self) -> bool {
        self.devices
            .values()
            .flat_map(|device| device.outputs())
            .any(|output| output.allow_tearing())
    }

    pub(crate) fn output_tearing_gate(
        &self,
        output: &Output,
    ) -> (Option<TearingFallback>, bool, bool) {
        self.devices
            .values()
            .flat_map(|device| device.outputs())
            .find(|native| native.output() == output)
            .map_or((Some(TearingFallback::Disabled), false, false), |native| {
                (
                    native.tearing_gate(),
                    native.allow_tearing(),
                    native.bypass_tearing_deadline(),
                )
            })
    }

    pub(crate) fn render(
        &mut self,
        targets: &[NativeRenderTarget],
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: crate::rendering::DisplayMode,
    ) -> (NativeRenderStatus, Option<NativeBackendError>) {
        if !self.rendering_active() {
            return (NativeRenderStatus::default(), None);
        }
        let mut outcomes = Vec::with_capacity(targets.len());
        let mut render_error = None;
        for device in self.devices.values_mut().filter(|device| {
            device.outputs().any(|output| {
                targets
                    .iter()
                    .any(|target| target.output == *output.output())
            })
        }) {
            if let Err((output, source)) =
                device.render(targets, surfaces, cursor, mode, &mut outcomes)
            {
                if source.is_session_access_loss() {
                    info!(
                        output,
                        %source,
                        "DRM access was revoked before the session pause event; deferring rendering"
                    );
                    self.pause_session_devices(super::NativeSessionAccess::Deactivating);
                    return (
                        NativeRenderStatus {
                            session_deactivated: true,
                            ..NativeRenderStatus::default()
                        },
                        None,
                    );
                }
                render_error = Some(NativeBackendError::RenderOutput { output, source });
                break;
            }
        }
        let mut status = NativeRenderStatus::default();
        for (output, result) in outcomes {
            status.output_count += 1;
            let outcome = result.outcome;
            if let Some(tearing) = result.tearing {
                status.tearing.push((output.clone(), tearing));
            }
            status.resize_failed |= result.resize_failed;
            status.opening_failed |= result.opening_failed;
            status.closing_failed |= result.closing_failed;
            if let Some(resources) = result.animation_resources {
                status.animation_resources.push((output.clone(), resources));
            }
            match outcome {
                RenderOutcome::Queued => status.queued_count += 1,
                RenderOutcome::Deferred => status.deferred_count += 1,
                RenderOutcome::QueueRetry => status.queue_retry_count += 1,
                RenderOutcome::NoDamage => status.no_damage_count += 1,
                RenderOutcome::PoweredOff => status.powered_off_count += 1,
            }
            trace!(
                output = output.name(),
                ?outcome,
                "native output render outcome"
            );
            if outcome == RenderOutcome::Queued {
                status.queued_outputs.push(output.clone());
            } else if outcome == RenderOutcome::QueueRetry {
                status.queue_retry_outputs.push(output.clone());
            } else if outcome == RenderOutcome::NoDamage {
                status.no_damage_outputs.push(output.clone());
            }
            if let Some(OutputRenderState {
                states,
                dmabuf_feedback,
            }) = result.state
            {
                status.frame_states.push(NativeFrameState {
                    output,
                    states,
                    dmabuf_feedback,
                });
            }
        }
        (status, render_error)
    }

    pub(crate) fn complete_page_flip(
        &mut self,
        device_id: u64,
        crtc: crtc::Handle,
    ) -> Result<Option<(Output, FrameCompletion)>, NativeBackendError> {
        if !self.rendering_active() {
            return Ok(None);
        }
        let Some(device) = self.devices.get_mut(&device_id) else {
            return Ok(None);
        };
        let Some(output) = device.output_for_crtc_mut(crtc) else {
            return Ok(None);
        };
        let name = output.name().to_owned();
        let output_handle = output.output().clone();
        match output.complete_page_flip() {
            Ok(completion) => Ok(Some((output_handle, completion))),
            Err(source) if source.is_session_access_loss() => {
                info!(
                    output = name,
                    %source,
                    "DRM access was revoked before page-flip completion; deferring completion"
                );
                self.pause_session_devices(super::NativeSessionAccess::Deactivating);
                Ok(None)
            }
            Err(source) => Err(NativeBackendError::FrameSubmitted {
                output: name,
                source,
            }),
        }
    }

    pub(crate) fn set_background(&mut self, background: sweets_config::Background) {
        self.background = background.clone();
        for device in self.devices.values_mut() {
            device.set_background(&background);
        }
    }

    pub(crate) fn set_background_artwork(
        &mut self,
        artwork: Option<crate::config::artwork::Artwork>,
    ) {
        self.artwork = artwork.clone();
        for device in self.devices.values_mut() {
            device.set_background_artwork(artwork.clone());
        }
    }

    /// formats every GPU renderer can import, since any of them may draw a buffer
    pub(crate) fn shm_formats(
        &mut self,
    ) -> Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format> {
        let mut formats: Option<Vec<_>> = None;
        for device in self.devices.values_mut() {
            let device_formats = device.shm_formats();
            formats = Some(match formats {
                Some(formats) => formats
                    .into_iter()
                    .filter(|format| device_formats.contains(format))
                    .collect(),
                None => device_formats,
            });
        }
        formats.unwrap_or_default()
    }

    pub(crate) fn dmabuf_feedback(&self) -> Option<smithay::wayland::dmabuf::DmabufFeedback> {
        let mut device_ids = self.devices.keys().copied().collect::<Vec<_>>();
        device_ids.sort_unstable();
        for device_id in device_ids {
            let device = &self.devices[&device_id];
            match device.dmabuf_feedback() {
                Ok(feedback) => return Some(feedback),
                Err(error) => {
                    warn!(
                        device_id,
                        path = ?device.path(),
                        %error,
                        "GPU cannot advertise DMA-BUF feedback"
                    );
                }
            }
        }
        None
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        let mut device_ids = self.devices.keys().copied().collect::<Vec<_>>();
        device_ids.sort_unstable();
        device_ids.into_iter().any(|device_id| {
            self.devices
                .get_mut(&device_id)
                .is_some_and(|device| device.import_dmabuf(dmabuf))
        })
    }

    pub(crate) fn capture_dma_configs(&self) -> Vec<(String, CaptureDmaConfig)> {
        self.devices
            .values()
            .filter_map(|device| {
                let config = device.capture_dma_config()?;
                Some(
                    device
                        .outputs()
                        .map(|output| (output.name().to_owned(), config.clone()))
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect()
    }

    pub(crate) fn capture(
        &mut self,
        scene: &crate::protocol::CaptureScene,
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mut damage_tracker: Option<&mut CaptureDamageTracker>,
    ) -> Result<Option<CaptureOutcome>, CaptureRenderError> {
        for device in self.devices.values_mut() {
            if !device
                .outputs()
                .any(|output| output.name() == target.output_name)
            {
                continue;
            }
            let result = device.capture(scene, cursor, target, buffer, damage_tracker.take())?;
            if result.is_some() {
                return Ok(result);
            }
        }
        Ok(None)
    }

    pub(crate) fn finish_capture_readback(
        &mut self,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mapping: &GlesMapping,
        range: std::ops::Range<usize>,
    ) -> Result<bool, CaptureRenderError> {
        for device in self.devices.values_mut() {
            if !device
                .outputs()
                .any(|output| output.name() == target.output_name)
            {
                continue;
            }
            return device.finish_capture_readback(target, buffer, mapping, range);
        }
        Ok(false)
    }
}
