use std::{error::Error, fmt, io, path::PathBuf};

use smithay::backend::{drm::DrmError, session::libseat};

use super::output::ScanoutError;

#[derive(Debug)]
pub(crate) enum NativeBackendError {
    Session(libseat::Error),
    Udev(io::Error),
    LibinputSeat,
    LibinputResume,
    NoUsableOutputs,
    OpenDrm {
        path: PathBuf,
        source: libseat::Error,
    },
    InitializeDrm {
        path: PathBuf,
        source: DrmError,
    },
    InitializeGpu {
        path: PathBuf,
        source: ScanoutError,
    },
    InspectDrm {
        path: PathBuf,
        source: io::Error,
    },
    RenderOutput {
        output: String,
        source: ScanoutError,
    },
    FrameSubmitted {
        output: String,
        source: ScanoutError,
    },
    ResumeOutput {
        output: String,
        source: ScanoutError,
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
            Self::LibinputResume => {
                write!(formatter, "failed to resume native input devices")
            }
            Self::NoUsableOutputs => {
                write!(formatter, "native session has no usable DRM outputs")
            }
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
            Self::InitializeGpu {
                path,
                source: error,
            } => write!(
                formatter,
                "failed to initialize GPU rendering for '{}': {error}",
                path.display()
            ),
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
            Self::RenderOutput {
                output,
                source: error,
            } => write!(
                formatter,
                "failed to render native output '{output}': {error}"
            ),
            Self::FrameSubmitted {
                output,
                source: error,
            } => write!(
                formatter,
                "failed to complete native output '{output}' page flip: {error}"
            ),
            Self::ResumeOutput {
                output,
                source: error,
            } => write!(
                formatter,
                "failed to resume native output '{output}': {error}"
            ),
        }
    }
}

impl Error for NativeBackendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Session(error) => Some(error),
            Self::Udev(error) => Some(error),
            Self::LibinputSeat | Self::LibinputResume => None,
            Self::NoUsableOutputs => None,
            Self::OpenDrm { source, .. } => Some(source),
            Self::InitializeDrm { source, .. } => Some(source),
            Self::InitializeGpu { source, .. } => Some(source),
            Self::InspectDrm { source, .. } => Some(source),
            Self::RenderOutput { source, .. } => Some(source),
            Self::FrameSubmitted { source, .. } => Some(source),
            Self::ResumeOutput { source, .. } => Some(source),
        }
    }
}
