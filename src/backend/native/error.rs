use std::{error::Error, fmt, io, path::PathBuf};

use smithay::backend::{drm::DrmError, session::libseat};

#[derive(Debug)]
pub(crate) enum NativeBackendError {
    Session(libseat::Error),
    Udev(io::Error),
    LibinputSeat,
    OpenDrm {
        path: PathBuf,
        source: libseat::Error,
    },
    InitializeDrm {
        path: PathBuf,
        source: DrmError,
    },
    InspectDrm {
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for NativeBackendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(error) => {
                write!(
                    formatter,
                    "failed to open a native session through libseat: {error}"
                )
            }
            Self::Udev(error) => {
                write!(
                    formatter,
                    "failed to initialize udev DRM monitoring: {error}"
                )
            }
            Self::LibinputSeat => write!(formatter, "failed to assign libinput to the active seat"),
            Self::OpenDrm {
                path,
                source: error,
            } => write!(
                formatter,
                "failed to open DRM device '{}' through libseat: {error}",
                path.display(),
            ),
            Self::InitializeDrm {
                path,
                source: error,
            } => {
                write!(
                    formatter,
                    "failed to initialize DRM device '{}': {error}",
                    path.display()
                )
            }
            Self::InspectDrm {
                path,
                source: error,
            } => {
                write!(
                    formatter,
                    "failed to inspect DRM device '{}': {error}",
                    path.display()
                )
            }
        }
    }
}

impl Error for NativeBackendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Session(error) => Some(error),
            Self::Udev(error) => Some(error),
            Self::LibinputSeat => None,
            Self::OpenDrm { source, .. } => Some(source),
            Self::InitializeDrm { source, .. } => Some(source),
            Self::InspectDrm { source, .. } => Some(source),
        }
    }
}
