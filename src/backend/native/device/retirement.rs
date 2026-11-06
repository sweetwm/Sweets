use std::{
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

use smithay::{
    backend::session::{Session, libseat},
    utils::DeviceFd,
};
use tracing::{info, warn};

use super::NativeDrmDevice;

/// why a DRM device is being retired, so one log line can say which path ran
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::backend::native) enum RetireReason {
    Shutdown,
    Removed,
    SourceInstallFailed,
    OpenFailed,
}

/// hands a DRM descriptor back to the seat that issued it
pub(super) fn return_to_seat(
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
                return;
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

/// returns the original broker descriptor after its remaining owners are gone
pub(crate) struct RetiredDrmDevice {
    session: libseat::LibSeatSession,
    fd: Option<DeviceFd>,
    id: u64,
    path: PathBuf,
    reason: RetireReason,
}

impl Drop for RetiredDrmDevice {
    fn drop(&mut self) {
        if let Some(fd) = self.fd.take() {
            return_to_seat(&mut self.session, fd, self.id, &self.path, self.reason);
        }
    }
}

impl NativeDrmDevice {
    /// releases scanout before pausing and returning the device to its seat
    pub(in crate::backend::native) fn retire(
        self,
        session: &mut libseat::LibSeatSession,
        reason: RetireReason,
    ) {
        drop(self.prepare_retirement(session.clone(), reason));
    }

    pub(in crate::backend::native) fn prepare_retirement(
        mut self,
        session: libseat::LibSeatSession,
        reason: RetireReason,
    ) -> RetiredDrmDevice {
        let device_id = self.id();
        let path = self.path().to_owned();

        if self.drm.is_active() && !matches!(reason, RetireReason::Removed) {
            info!(
                device_id,
                ?path,
                ?reason,
                "retiring DRM device: releasing outputs before pause"
            );
            // Smithay clears active scanout on surface drop, before pause revokes DRM access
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

        RetiredDrmDevice {
            session,
            fd: Some(device_fd),
            id: device_id,
            path,
            reason,
        }
    }
}
