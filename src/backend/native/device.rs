use std::path::{Path, PathBuf};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        drm::{DrmDevice, DrmDeviceFd, DrmDeviceNotifier},
        session::{Session, libseat},
    },
    reexports::{
        drm::control::{
            Device as ControlDevice, ModeTypeFlags,
            connector::{self, State as ConnectorState},
        },
        rustix::fs::OFlags,
    },
    utils::DeviceFd,
};
use tracing::{debug, info};

use super::NativeBackendError;

pub(crate) struct NativeDrmSource {
    pub(crate) device_id: u64,
    pub(crate) path: PathBuf,
    pub(crate) notifier: DrmDeviceNotifier,
}

pub(super) struct NativeDrmDevice {
    id: u64,
    path: PathBuf,
    drm: DrmDevice,
    registration: Option<RegistrationToken>,
}

impl NativeDrmDevice {
    pub(super) fn open(
        id: u64,
        path: PathBuf,
        session: &mut libseat::LibSeatSession,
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
        inspect_connectors(&drm, id, &path)?;

        info!(device_id = id, ?path, "opened DRM device for discovery");
        Ok((
            Self {
                id,
                path: path.clone(),
                drm,
                registration: None,
            },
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

    pub(super) fn set_registration(&mut self, token: RegistrationToken) {
        self.registration = Some(token);
    }

    pub(super) fn take_registration(&mut self) -> Option<RegistrationToken> {
        self.registration.take()
    }

    pub(super) fn pause(&mut self) {
        self.drm.pause();
    }

    pub(super) fn activate(&mut self) -> Result<(), NativeBackendError> {
        self.drm
            .activate(false)
            .map_err(|source| NativeBackendError::InitializeDrm {
                path: self.path.clone(),
                source,
            })
    }

    pub(super) fn refresh_connectors(&mut self) -> Result<(), NativeBackendError> {
        inspect_connectors(&self.drm, self.id, &self.path)
    }
}

fn inspect_connectors(
    drm: &DrmDevice,
    device_id: u64,
    path: &Path,
) -> Result<(), NativeBackendError> {
    let resources = drm
        .resource_handles()
        .map_err(|source| NativeBackendError::InspectDrm {
            path: path.to_path_buf(),
            source,
        })?;
    let mut connected = 0;

    for handle in resources.connectors() {
        let connector =
            drm.get_connector(*handle, false)
                .map_err(|source| NativeBackendError::InspectDrm {
                    path: path.to_path_buf(),
                    source,
                })?;
        if connector.state() != ConnectorState::Connected {
            continue;
        }

        connected += 1;
        log_connector(device_id, path, &connector);
    }

    info!(
        device_id,
        ?path,
        connected_connectors = connected,
        "discovered DRM connectors"
    );
    Ok(())
}

fn log_connector(device_id: u64, path: &Path, connector: &connector::Info) {
    let name = format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    );
    info!(
        device_id,
        ?path,
        connector = %name,
        physical_size_mm = ?connector.size(),
        modes = connector.modes().len(),
        "connected DRM connector"
    );

    for mode in connector.modes() {
        let (width, height) = mode.size();
        debug!(
            device_id,
            connector = %name,
            mode = %mode.name().to_string_lossy(),
            width,
            height,
            refresh_hz = mode.vrefresh(),
            preferred = mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            "available DRM mode"
        );
    }
}
