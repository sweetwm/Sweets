mod config;
mod crtc;

use std::{
    iter::zip,
    os::fd::OwnedFd,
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
    capture::{CaptureBuffer, CaptureDmaConfig, CaptureOutcome, CaptureTarget},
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
    render_config: sweets_config::NativeRenderConfig,
    forced_hdr: Vec<String>,
    registration: Option<RegistrationToken>,
}

/// why a DRM device is being retired, so one log line can say which path ran
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RetireReason {
    Shutdown,
    Removed,
    SourceInstallFailed,
    OpenFailed,
}

/// hands a DRM descriptor back to the seat that issued it
fn return_to_seat(
    session: &mut libseat::LibSeatSession,
    device_fd: DeviceFd,
    device_id: u64,
    path: &Path,
    reason: RetireReason,
) {
    let reclaimed: Result<OwnedFd, DeviceFd> = device_fd.try_into();
    match reclaimed {
        Ok(fd) => {
            info!(
                device_id,
                ?path,
                ?reason,
                "retiring DRM device: closing session device"
            );
            if let Err(error) = session.close(fd) {
                warn!(
                    device_id,
                    ?path,
                    ?reason,
                    %error,
                    "failed to close DRM device through the native session"
                );
            }
            info!(
                device_id,
                ?path,
                ?reason,
                "retiring DRM device: closed session device"
            );
        }
        Err(_fd) => warn!(
            device_id,
            ?path,
            ?reason,
            "could not close DRM session device explicitly because file descriptor references remain"
        ),
    }
}

impl NativeDrmDevice {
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
        selected_outputs: &[smithay::output::Output],
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        secure_scene: bool,
        fullscreen_outputs: &[String],
    ) -> Result<Vec<(smithay::output::Output, OutputRenderResult)>, (String, ScanoutError)> {
        let (renderer, views) = self.gpu.render_context();
        let mut outcomes = Vec::with_capacity(self.outputs.len());
        for output in self
            .outputs
            .iter_mut()
            .filter(|output| selected_outputs.contains(output.output()))
        {
            output
                .reacquire_hdr_signalling(&self.drm)
                .map_err(|error| (output.name().to_owned(), error))?;
            let outcome = output
                .render_with_queue_recovery(
                    renderer,
                    views,
                    surfaces,
                    cursor,
                    secure_scene,
                    fullscreen_outputs.iter().any(|name| name == output.name()),
                )
                .map_err(|error| (output.name().to_owned(), error))?;
            outcomes.push((output.output().clone(), outcome));
        }
        Ok(outcomes)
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
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut smithay::backend::renderer::damage::OutputDamageTracker>,
        reuse_display_frame: bool,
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
                reuse_display_frame,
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

    pub(super) fn permit_queue_retries(&mut self) {
        for output in &mut self.outputs {
            output.permit_queue_retry();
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

    /// Releases scanout before pausing and returning the device to its seat.
    pub(super) fn retire(mut self, session: &mut libseat::LibSeatSession, reason: RetireReason) {
        let device_id = self.id();
        let path = self.path().to_owned();

        if self.drm.is_active() && !matches!(reason, RetireReason::Removed) {
            info!(
                device_id,
                ?path,
                ?reason,
                "retiring DRM device: releasing outputs before pause"
            );
            // Smithay clears active scanout on surface drop, before pause revokes DRM access.
            self.retire_outputs();
        }

        info!(device_id, ?path, ?reason, "retiring DRM device: pausing");
        self.pause();
        info!(device_id, ?path, ?reason, "retiring DRM device: paused");

        info!(
            device_id,
            ?path,
            ?reason,
            "retiring DRM device: destroying renderer and outputs"
        );
        let device_fd = self.drm.device_fd().device_fd();
        drop(self);
        info!(
            device_id,
            ?path,
            ?reason,
            "retiring DRM device: destroyed renderer and outputs"
        );

        return_to_seat(session, device_fd, device_id, &path, reason);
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
