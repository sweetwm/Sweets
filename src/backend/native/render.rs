use smithay::{
    backend::{allocator::dmabuf::Dmabuf, session::Session},
    output::Output,
    reexports::drm::control::crtc,
};
use tracing::{trace, warn};

use super::{
    NativeBackend, NativeBackendError,
    output::{FrameCompletion, RenderOutcome},
};
use crate::{
    capture::{CaptureBuffer, CaptureDmaConfig, CaptureOutcome, CaptureTarget},
    rendering::CaptureRenderError,
};
use crate::{rendering::CursorSnapshot, shell::SceneElement};

#[derive(Default)]
pub(crate) struct NativeRenderStatus {
    pub(crate) callback_outputs: Vec<Output>,
    pub(crate) output_count: usize,
    pub(crate) queued_count: usize,
    pub(crate) deferred_count: usize,
    pub(crate) no_damage_count: usize,
    pub(crate) powered_off_count: usize,
}

impl NativeBackend {
    pub(crate) fn render(
        &mut self,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        secure_scene: bool,
    ) -> Result<NativeRenderStatus, NativeBackendError> {
        if !self.session.is_active() {
            return Ok(NativeRenderStatus::default());
        }
        let mut status = NativeRenderStatus::default();
        for device in self.devices.values_mut() {
            let outcomes = device
                .render(surfaces, cursor, secure_scene)
                .map_err(|(output, source)| NativeBackendError::RenderOutput { output, source })?;
            for (output, outcome) in outcomes {
                status.output_count += 1;
                match outcome {
                    RenderOutcome::Queued => status.queued_count += 1,
                    RenderOutcome::Deferred => status.deferred_count += 1,
                    RenderOutcome::NoDamage => status.no_damage_count += 1,
                    RenderOutcome::PoweredOff => status.powered_off_count += 1,
                }
                trace!(
                    output = output.name(),
                    ?outcome,
                    "native output render outcome"
                );
                if outcome == RenderOutcome::NoDamage {
                    status.callback_outputs.push(output);
                }
            }
        }
        Ok(status)
    }

    pub(crate) fn complete_page_flip(
        &mut self,
        device_id: u64,
        crtc: crtc::Handle,
    ) -> Result<Option<(Output, FrameCompletion)>, NativeBackendError> {
        let Some(device) = self.devices.get_mut(&device_id) else {
            return Ok(None);
        };
        let Some(output) = device.output_for_crtc_mut(crtc) else {
            return Ok(None);
        };
        let name = output.name().to_owned();
        output
            .complete_page_flip()
            .map(|completion| Some((output.output().clone(), completion)))
            .map_err(|source| NativeBackendError::FrameSubmitted {
                output: name,
                source,
            })
    }

    pub(crate) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
        for device in self.devices.values_mut() {
            device.set_clear_color(clear_color);
        }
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
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mut damage_tracker: Option<&mut smithay::backend::renderer::damage::OutputDamageTracker>,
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
}
