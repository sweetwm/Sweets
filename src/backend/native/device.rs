use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier},
        session::{Session, libseat},
    },
    reexports::{drm::control::crtc, rustix::fs::OFlags},
    utils::DeviceFd,
};
use tracing::{info, warn};

use super::{NativeBackendError, connector::discover_connectors, output::NativeOutput};
use super::{
    gpu::NativeGpu,
    output::{RenderOutcome, ScanoutError},
};
use crate::{rendering::CursorSnapshot, shell::SceneElement};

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
    clear_color: [f32; 4],
    registration: Option<RegistrationToken>,
}

impl NativeDrmDevice {
    pub(super) fn open(
        id: u64,
        path: PathBuf,
        session: &mut libseat::LibSeatSession,
        clear_color: [f32; 4],
    ) -> Result<(Self, NativeDrmSource), NativeBackendError> {
        let fd = session
            .open(&path, OFlags::RDWR | OFlags::CLOEXEC)
            .map_err(|source| NativeBackendError::OpenDrm {
                path: path.clone(),
                source,
            })?;
        let (drm, notifier) =
            DrmDevice::new(DrmDeviceFd::new(DeviceFd::from(fd)), false).map_err(|source| {
                NativeBackendError::InitializeDrm {
                    path: path.clone(),
                    source,
                }
            })?;
        let gpu = NativeGpu::new(&drm).map_err(|source| NativeBackendError::InitializeGpu {
            path: path.clone(),
            source,
        })?;
        let mut device = Self {
            id,
            path: path.clone(),
            drm,
            gpu,
            outputs: Vec::new(),
            clear_color,
            registration: None,
        };
        device.rebuild_outputs()?;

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

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn outputs(&self) -> impl Iterator<Item = &NativeOutput> {
        self.outputs.iter()
    }

    pub(super) fn outputs_mut(&mut self) -> impl Iterator<Item = &mut NativeOutput> {
        self.outputs.iter_mut()
    }

    pub(super) fn render(
        &mut self,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
    ) -> Result<Vec<(smithay::output::Output, RenderOutcome)>, (String, ScanoutError)> {
        let renderer = self.gpu.renderer();
        let mut outcomes = Vec::with_capacity(self.outputs.len());
        for output in &mut self.outputs {
            let outcome = output
                .render(renderer, surfaces, cursor)
                .map_err(|error| (output.name().to_owned(), error))?;
            outcomes.push((output.output().clone(), outcome));
        }
        Ok(outcomes)
    }

    pub(super) fn dmabuf_feedback(
        &self,
    ) -> Result<smithay::wayland::dmabuf::DmabufFeedback, ScanoutError> {
        self.gpu.feedback()
    }

    pub(super) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.gpu.import_dmabuf(dmabuf)
    }

    pub(super) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
        for output in &mut self.outputs {
            output.set_clear_color(clear_color);
        }
    }

    pub(super) fn output_for_crtc_mut(&mut self, crtc: crtc::Handle) -> Option<&mut NativeOutput> {
        self.outputs.iter_mut().find(|output| output.crtc() == crtc)
    }

    pub(super) fn set_registration(&mut self, token: RegistrationToken) {
        self.registration = Some(token);
    }

    pub(super) fn take_registration(&mut self) -> Option<RegistrationToken> {
        self.registration.take()
    }

    pub(super) fn retire_outputs(&mut self) {
        self.outputs.clear();
    }

    pub(super) fn pause(&mut self) {
        for output in &mut self.outputs {
            output.pause();
        }
        self.drm.pause();
    }

    pub(super) fn activate(&mut self) -> Result<(), NativeBackendError> {
        self.drm
            .activate(false)
            .map_err(|source| NativeBackendError::InitializeDrm {
                path: self.path.clone(),
                source,
            })?;
        for output in &mut self.outputs {
            output
                .resume()
                .map_err(|source| NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source,
                })?;
        }
        self.rebuild_outputs()
    }

    pub(super) fn rebuild_outputs(&mut self) -> Result<(), NativeBackendError> {
        let candidates = discover_connectors(&self.drm, self.id, &self.path)?;
        let existing = self
            .outputs
            .drain(..)
            .map(|output| (output.name().to_owned(), output))
            .collect::<HashMap<_, _>>();
        let mut existing = existing;
        let mut used_crtcs = HashSet::new();
        let mut outputs = Vec::new();

        for candidate in candidates {
            let previous = match existing.remove(&candidate.name) {
                Some(output)
                    if output.matches(&candidate) && !used_crtcs.contains(&output.crtc()) =>
                {
                    used_crtcs.insert(output.crtc());
                    outputs.push(output);
                    continue;
                }
                Some(output) => Some(output.output().clone()),
                None => None,
            };

            let Some(crtc) = candidate
                .compatible_crtcs
                .iter()
                .copied()
                .find(|crtc| !used_crtcs.contains(crtc))
            else {
                warn!(
                    device_id = self.id,
                    connector = %candidate.name,
                    "skipping connector without an unused compatible CRTC"
                );
                continue;
            };

            match NativeOutput::new(
                &mut self.drm,
                &mut self.gpu,
                candidate,
                crtc,
                previous,
                self.clear_color,
            ) {
                Ok(output) => {
                    used_crtcs.insert(crtc);
                    outputs.push(output);
                }
                Err(error) => {
                    warn!(
                        device_id = self.id,
                        path = ?self.path,
                        %error,
                        "failed to initialize connected DRM output"
                    );
                }
            }
        }

        self.outputs = outputs;
        Ok(())
    }
}
