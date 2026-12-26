mod config;
mod crtc;
mod retirement;

pub(super) use retirement::RetireReason;
pub(crate) use retirement::RetiredDrmDevice;
use retirement::return_to_seat;

use std::{
    iter::zip,
    path::{Path, PathBuf},
};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier},
        renderer::gles::GlesMapping,
        session::{Session, libseat},
    },
    reexports::{
        drm::control::{Device as ControlDevice, crtc::Handle as CrtcHandle},
        rustix::fs::OFlags,
    },
    utils::DeviceFd,
};
use tracing::{info, warn};

use super::{NativeBackendError, error::ScanoutError, output::NativeOutput};
use super::{gpu::NativeGpu, output::OutputRenderResult};
use crate::{
    capture::{
        CaptureBuffer, CaptureDamageTracker, CaptureDmaConfig, CaptureOutcome, CaptureTarget,
    },
    rendering::{CaptureRenderError, CursorSnapshot, finish_capture_readback},
    shell::SceneElement,
};

pub(crate) struct NativeDrmSource {
    pub(crate) device_id: u64,
    pub(crate) path: PathBuf,
    pub(crate) notifier: DrmDeviceNotifier,
}

pub(super) struct NativeDrmDevice {
    id: u64,
    path: PathBuf,
    drm: DrmDevice,
    gpu: NativeGpu,
    outputs: Vec<NativeOutput>,
    background: sweets_config::Background,
    artwork: Option<crate::config::artwork::Artwork>,
    render_config: sweets_config::NativeRenderConfig,
    forced_hdr: Vec<String>,
    registration: Option<RegistrationToken>,
}

impl NativeDrmDevice {
    pub(super) fn graphics_info(&self) -> sweets_ipc::GraphicsInfo {
        let mut info = self.gpu.graphics_info().clone();
        info.device = self
            .path
            .file_name()
            .map(|name| crate::system_info::text(&name.to_string_lossy()))
            .unwrap_or_else(|| "unknown".into());
        info.outputs = self
            .outputs()
            .take(sweets_ipc::MAX_OUTPUTS)
            .map(|output| crate::system_info::text(output.name()))
            .collect();
        info.outputs.sort_unstable();
        info
    }
    /// collects pending client-buffer copy completions
    pub(super) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        self.outputs
            .iter()
            .flat_map(|output| output.take_retained_copy_fences())
            .collect()
    }

    fn initialize(
        path: &Path,
        device_fd: DrmDeviceFd,
    ) -> Result<(DrmDevice, DrmDeviceNotifier), NativeBackendError> {
        DrmDevice::new(device_fd, false).map_err(|source| NativeBackendError::InitializeDrm {
            path: path.to_path_buf(),
            source,
        })
    }

    pub(super) fn open(
        id: u64,
        path: PathBuf,
        session: &mut libseat::LibSeatSession,
        background: sweets_config::Background,
        render_config: sweets_config::NativeRenderConfig,
        forced_hdr: Vec<String>,
    ) -> Result<(Self, NativeDrmSource), NativeBackendError> {
        let fd = session
            .open(&path, OFlags::RDWR | OFlags::CLOEXEC)
            .map_err(|source| NativeBackendError::OpenDrm {
                path: path.clone(),
                source,
            })?;
        let device_fd = DrmDeviceFd::new(DeviceFd::from(fd));
        let retained = device_fd.device_fd();
        let (drm, notifier) = match Self::initialize(&path, device_fd) {
            Ok(initialized) => initialized,
            Err(error) => {
                return_to_seat(session, retained, id, &path, RetireReason::OpenFailed);
                return Err(error);
            }
        };
        let gpu = match NativeGpu::new(&drm) {
            Ok(gpu) => gpu,
            Err(source) => {
                drop((drm, notifier));
                return_to_seat(session, retained, id, &path, RetireReason::OpenFailed);
                return Err(NativeBackendError::InitializeGpu {
                    path: path.clone(),
                    source,
                });
            }
        };
        let device = Self {
            id,
            path: path.clone(),
            drm,
            gpu,
            outputs: Vec::new(),
            background,
            artwork: None,
            render_config,
            forced_hdr,
            registration: None,
        };
        info!(
            device_id = id,
            ?path,
            outputs = device.outputs.len(),
            "opened DRM device"
        );
        Ok((
            device,
            NativeDrmSource {
                device_id: id,
                path,
                notifier,
            },
        ))
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn syncobj_import_device(&self) -> DrmDeviceFd {
        self.drm.device_fd().clone()
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn renderer_mut(&mut self) -> &mut smithay::backend::renderer::gles::GlesRenderer {
        self.gpu.renderer()
    }

    pub(super) fn outputs(&self) -> impl Iterator<Item = &NativeOutput> {
        self.outputs.iter()
    }

    pub(super) fn outputs_mut(&mut self) -> impl Iterator<Item = &mut NativeOutput> {
        self.outputs.iter_mut()
    }

    pub(super) fn replace_render_config(&mut self, config: sweets_config::NativeRenderConfig) {
        self.render_config = config;
        for output in &mut self.outputs {
            output.replace_render_config(config);
        }
    }

    pub(super) fn render(
        &mut self,
        targets: &[super::render::NativeRenderTarget],
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: crate::rendering::DisplayMode,
        outcomes: &mut Vec<(smithay::output::Output, OutputRenderResult)>,
    ) -> Result<(), (String, ScanoutError)> {
        let (renderer, views) = self.gpu.render_context();
        for output in &mut self.outputs {
            let Some(target) = targets
                .iter()
                .find(|target| target.output == *output.output())
            else {
                continue;
            };
            output
                .reacquire_hdr_signalling(&self.drm)
                .map_err(|error| (output.name().to_owned(), error))?;
            let outcome = output
                .render_with_queue_recovery(renderer, views, surfaces, cursor, mode, target)
                .map_err(|error| (output.name().to_owned(), error))?;
            outcomes.push((output.output().clone(), outcome));
        }
        Ok(())
    }

    pub(super) fn shm_formats(
        &mut self,
    ) -> Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format> {
        smithay::backend::renderer::ImportMemWl::shm_formats(self.gpu.renderer()).collect()
    }

    pub(super) fn dmabuf_feedback(
        &self,
    ) -> Result<smithay::wayland::dmabuf::DmabufFeedback, ScanoutError> {
        self.gpu.feedback()
    }

    pub(super) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.gpu.import_dmabuf(dmabuf)
    }

    pub(super) fn capture_dma_config(&self) -> Option<CaptureDmaConfig> {
        self.gpu.capture_dma_config()
    }

    pub(super) fn capture(
        &mut self,
        scene: &crate::protocol::CaptureScene,
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut CaptureDamageTracker>,
    ) -> Result<Option<CaptureOutcome>, CaptureRenderError> {
        let Some(output) = self
            .outputs
            .iter_mut()
            .find(|output| output.name() == target.output_name)
        else {
            return Ok(None);
        };
        let (renderer, views) = self.gpu.render_context();
        output
            .capture(
                renderer,
                views,
                scene,
                cursor,
                target,
                buffer,
                damage_tracker,
            )
            .map(Some)
    }

    pub(super) fn finish_capture_readback(
        &mut self,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mapping: &GlesMapping,
        range: std::ops::Range<usize>,
    ) -> Result<bool, CaptureRenderError> {
        finish_capture_readback(self.gpu.renderer(), target, buffer, mapping, range).map(|()| true)
    }

    pub(super) fn set_background(&mut self, background: &sweets_config::Background) {
        self.background = background.clone();
        for output in &mut self.outputs {
            output.set_background(background);
        }
    }

    pub(super) fn set_background_artwork(
        &mut self,
        artwork: Option<crate::config::artwork::Artwork>,
    ) {
        self.artwork = artwork;
        for output in &mut self.outputs {
            output.set_background_artwork(self.artwork.as_ref());
        }
    }

    pub(super) fn output_for_crtc_mut(&mut self, crtc: CrtcHandle) -> Option<&mut NativeOutput> {
        self.outputs.iter_mut().find(|output| output.crtc() == crtc)
    }

    pub(super) fn set_registration(&mut self, token: RegistrationToken) {
        self.registration = Some(token);
    }

    pub(super) fn take_registration(&mut self) -> Option<RegistrationToken> {
        self.registration.take()
    }

    pub(super) fn retire_outputs(&mut self) {
        self.install_outputs(Vec::new());
    }

    /// installs this device's output set and releases the images of whatever
    /// left it
    pub(in crate::backend::native) fn install_outputs(&mut self, outputs: Vec<NativeOutput>) {
        self.outputs = outputs;
        let live = self
            .outputs
            .iter()
            .map(|output| output.name().to_owned())
            .collect::<Vec<_>>();
        self.gpu.view_images().retain_outputs(&live);
    }

    pub(super) fn set_gamma(
        &self,
        output_name: &str,
        ramp: Option<&[u16]>,
    ) -> Result<bool, crate::backend::BackendGammaError> {
        let Some(output) = self
            .outputs
            .iter()
            .find(|output| output.name() == output_name)
        else {
            return Ok(false);
        };
        if ramp.is_some() && output.hdr_active() {
            return Err(crate::backend::BackendGammaError::Unsupported(
                output_name.to_owned(),
            ));
        }
        let info = self
            .drm
            .get_crtc(output.crtc())
            .map_err(crate::backend::BackendGammaError::Native)?;
        let size = usize::try_from(info.gamma_length())
            .map_err(|_| crate::backend::BackendGammaError::Unsupported(output_name.to_owned()))?;
        if size == 0 {
            return Err(crate::backend::BackendGammaError::Unsupported(
                output_name.to_owned(),
            ));
        }
        let identity;
        let ramp = match ramp {
            Some(ramp) if ramp.len() == size * 3 => ramp,
            Some(_) => {
                return Err(crate::backend::BackendGammaError::InvalidRamp(
                    output_name.to_owned(),
                ));
            }
            None => {
                identity = identity_gamma(size);
                &identity
            }
        };
        let (red, remaining) = ramp.split_at(size);
        let (green, blue) = remaining.split_at(size);
        self.drm
            .set_gamma(output.crtc(), red, green, blue)
            .map_err(crate::backend::BackendGammaError::Native)?;
        Ok(true)
    }

    /// returns HDR outputs to SDR, blanked, while this session still owns DRM
    pub(super) fn release_hdr_signalling(&mut self) {
        for output in &mut self.outputs {
            output.release_hdr_signalling(&self.drm);
        }
    }

    pub(super) fn has_hdr_signalling(&self) -> bool {
        self.outputs.iter().any(NativeOutput::hdr_signalling)
    }

    pub(super) fn pause(&mut self) {
        for output in &mut self.outputs {
            output.pause();
        }
        self.drm.pause();
    }

    pub(super) fn activate(&mut self) -> Result<(), NativeBackendError> {
        // legacy
        let legacy = !self.drm.is_atomic();
        if legacy {
            info!(
                device_id = self.id(),
                path = ?self.path,
                "legacy DRM device: resuming with a full modeset"
            );
        }
        self.drm
            .activate(legacy)
            .map_err(|source| NativeBackendError::InitializeDrm {
                path: self.path.clone(),
                source,
            })?;
        for output in &mut self.outputs {
            // another session may have rewritten the connector while this one
            // was paused, and no page flip is in flight until `resume`
            output
                .restore_color(&self.drm)
                .map_err(|source| NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source,
                })?;
            output.restore_neutral_gamma(&self.drm).map_err(|source| {
                NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source,
                }
            })?;
            if let Err(error) = output.restore_rgb_range(&self.drm) {
                warn!(
                    output = output.name(),
                    %error,
                    "failed to restore the configured RGB range after session resume"
                );
            }
            output
                .resume()
                .map_err(|source| NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source,
                })?;
        }
        Ok(())
    }

    /// turns off screens the text console lit that no output here drives
    pub(super) fn turn_off_unused_screens(&self) {
        let resources = match self.drm.resource_handles() {
            Ok(resources) => resources,
            Err(error) => {
                warn!(device_id = self.id, %error, "failed to look for unused screens");
                return;
            }
        };
        for &crtc in resources.crtcs() {
            if self.outputs.iter().any(|output| output.crtc() == crtc)
                || self
                    .drm
                    .get_crtc(crtc)
                    .is_ok_and(|info| info.mode().is_none())
            {
                continue;
            }
            match self.drm.set_crtc(crtc, None, (0, 0), &[], None) {
                Ok(()) => info!(device_id = self.id, ?crtc, "turned off an unused screen"),
                Err(error) => {
                    warn!(device_id = self.id, ?crtc, %error, "failed to turn off an unused screen");
                }
            }
        }
    }

    pub(super) fn retry_session_recovery_outputs(
        &mut self,
        output_names: &[String],
    ) -> Result<Vec<String>, NativeBackendError> {
        let mut recovered = Vec::new();
        for output in &mut self.outputs {
            if !output.is_powered() || !output_names.iter().any(|name| name == output.name()) {
                continue;
            }
            let name = output.name().to_owned();
            output
                .retry_session_recovery()
                .map_err(|source| NativeBackendError::ResumeOutput {
                    output: name.clone(),
                    source,
                })?;
            recovered.push(name);
        }
        Ok(recovered)
    }
}

pub(super) fn identity_gamma(size: usize) -> Vec<u16> {
    let mut ramp = vec![0; size.saturating_mul(3)];
    if size <= 1 {
        ramp.fill(u16::MAX);
        return ramp;
    }
    let (red, remaining) = ramp.split_at_mut(size);
    let (green, blue) = remaining.split_at_mut(size);
    let denominator = (size - 1) as u64;
    for (index, ((red, green), blue)) in zip(zip(red, green), blue).enumerate() {
        let value = (u64::from(u16::MAX) * index as u64 / denominator) as u16;
        *red = value;
        *green = value;
        *blue = value;
    }
    ramp
}
