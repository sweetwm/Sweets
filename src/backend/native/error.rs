use std::{error::Error, fmt, io, path::PathBuf};

use smithay::backend::{drm::DrmError, session::libseat};

use crate::backend::output_config::OutputConfigError;
use crate::desktop::OutputPlacementError;

type BoxedError = Box<dyn Error + Send + Sync>;

#[derive(Debug)]
pub(crate) enum ScanoutError {
    CreateSurface(DrmError),
    Gbm(BoxedError),
    Egl(BoxedError),
    Renderer(BoxedError),
    DmabufFeedback(BoxedError),
    MissingRenderNode,
    /// output construction failed after another session took DRM
    SessionAccessLost(Box<Self>),
    Compositor(BoxedError),
    AdaptiveSync(BoxedError),
    AdaptiveSyncUnsupported,
    RgbRange(BoxedError),
    RgbRangeUnsupported,
    Hdr(BoxedError),
    HdrSignalling(BoxedError),
    NeutralGamma(BoxedError),
    Render(BoxedError),
    Sync(BoxedError),
    Queue(BoxedError),
    FrameSubmitted(BoxedError),
    DiscardInterruptedFrame(DrmError),
    Reset(DrmError),
    Power(DrmError),
}

impl fmt::Display for ScanoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if matches!(self, Self::MissingRenderNode) {
            return write!(
                formatter,
                "failed while finding the EGL render node: no render node is available"
            );
        }
        let operation = match self {
            Self::SessionAccessLost(_) => "building the output without DRM access",
            Self::CreateSurface(_) => "creating the DRM surface",
            Self::Gbm(_) => "creating the GBM device",
            Self::Egl(_) => "initializing EGL",
            Self::Renderer(_) => "initializing the GLES renderer",
            Self::DmabufFeedback(_) => "building DMA-BUF feedback",
            Self::MissingRenderNode => {
                unreachable!("a missing render node returns above this table")
            }
            Self::Compositor(_) => "creating the DRM compositor",
            Self::AdaptiveSync(_) => "changing adaptive-sync state",
            Self::AdaptiveSyncUnsupported => {
                return write!(
                    formatter,
                    "adaptive sync is not supported by the DRM output"
                );
            }
            Self::RgbRange(_) => "changing the connector RGB range",
            Self::RgbRangeUnsupported => {
                return write!(
                    formatter,
                    "the DRM connector does not expose a configurable RGB range"
                );
            }
            Self::Hdr(_) => "rendering the HDR scene",
            Self::HdrSignalling(_) => "signalling HDR10 on the connector",
            Self::NeutralGamma(_) => "writing a neutral gamma ramp for HDR",
            Self::Render(_) => "rendering the output frame",
            Self::Sync(_) => "waiting for GPU rendering",
            Self::Queue(_) => "queueing the output frame",
            Self::FrameSubmitted(_) => "completing the page flip",
            Self::DiscardInterruptedFrame(_) => {
                "discarding an interrupted frame after session resume"
            }
            Self::Reset(_) => "resetting the DRM compositor after session resume",
            Self::Power(_) => "changing output power state",
        };
        write!(
            formatter,
            "failed while {operation}: {}",
            self.source_error()
        )
    }
}

impl Error for ScanoutError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::MissingRenderNode | Self::AdaptiveSyncUnsupported | Self::RgbRangeUnsupported => {
                None
            }
            _ => Some(self.source_error()),
        }
    }
}

impl ScanoutError {
    fn source_error(&self) -> &(dyn Error + 'static) {
        match self {
            Self::CreateSurface(error)
            | Self::DiscardInterruptedFrame(error)
            | Self::Reset(error)
            | Self::Power(error) => error,
            Self::SessionAccessLost(error) => error.as_ref(),
            Self::Gbm(error)
            | Self::Egl(error)
            | Self::Renderer(error)
            | Self::DmabufFeedback(error)
            | Self::Compositor(error)
            | Self::AdaptiveSync(error)
            | Self::RgbRange(error)
            | Self::Hdr(error)
            | Self::HdrSignalling(error)
            | Self::NeutralGamma(error)
            | Self::Render(error)
            | Self::Sync(error)
            | Self::Queue(error)
            | Self::FrameSubmitted(error) => error.as_ref(),
            Self::MissingRenderNode | Self::AdaptiveSyncUnsupported | Self::RgbRangeUnsupported => {
                unreachable!("source-less variants are answered by `Error::source` first")
            }
        }
    }

    pub(super) fn is_session_access_loss(&self) -> bool {
        if matches!(self, Self::SessionAccessLost(_)) {
            return true;
        }
        let mut source = Some(self.source_error());
        while let Some(error) = source {
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
                || error
                    .downcast_ref::<DrmError>()
                    .is_some_and(|error| matches!(error, DrmError::DeviceInactive))
            {
                return true;
            }
            source = error.source();
        }
        false
    }

    /// whether a refused page flip only means "not yet"
    pub(super) fn is_transient_queue_failure(&self) -> bool {
        if !matches!(self, Self::Queue(_)) {
            return false;
        }
        let mut source = Some(self.source_error());
        while let Some(error) = source {
            if error.downcast_ref::<io::Error>().is_some_and(|error| {
                matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::ResourceBusy
                        | io::ErrorKind::OutOfMemory
                )
            }) {
                return true;
            }
            source = error.source();
        }
        false
    }
}

#[derive(Debug)]
pub(crate) enum NativeBackendError {
    Session(libseat::Error),
    Udev(io::Error),
    LibinputSeat,
    LibinputDispatch(io::Error),
    LibinputResume,
    NoUsableOutputs,
    OutputConfig(OutputConfigError),
    OutputPlacement(OutputPlacementError),
    NoCrtc {
        output: String,
    },
    UnknownOutput {
        output: String,
    },
    ConfigureOutput {
        output: String,
        source: ScanoutError,
    },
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
    PowerOutput {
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
            Self::LibinputDispatch(error) => {
                write!(
                    formatter,
                    "failed to enumerate native input devices: {error}"
                )
            }
            Self::LibinputResume => {
                write!(formatter, "failed to resume native input devices")
            }
            Self::NoUsableOutputs => {
                write!(formatter, "native session has no usable DRM outputs")
            }
            Self::OutputConfig(error) => write!(formatter, "invalid output configuration: {error}"),
            Self::OutputPlacement(error) => write!(formatter, "invalid output placement: {error}"),
            Self::NoCrtc { output } => {
                write!(
                    formatter,
                    "no compatible CRTC is available for output `{output}`"
                )
            }
            Self::UnknownOutput { output } => write!(formatter, "unknown output `{output}`"),
            Self::ConfigureOutput {
                output,
                source: error,
            } => write!(formatter, "failed to configure output `{output}`: {error}"),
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
            Self::PowerOutput {
                output,
                source: error,
            } => write!(
                formatter,
                "failed to change native output '{output}' power state: {error}"
            ),
        }
    }
}

impl Error for NativeBackendError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Session(error) => Some(error),
            Self::Udev(error) => Some(error),
            Self::LibinputDispatch(error) => Some(error),
            Self::LibinputSeat | Self::LibinputResume => None,
            Self::NoUsableOutputs | Self::NoCrtc { .. } | Self::UnknownOutput { .. } => None,
            Self::OutputConfig(error) => Some(error),
            Self::OutputPlacement(error) => Some(error),
            Self::ConfigureOutput { source, .. } => Some(source),
            Self::OpenDrm { source, .. } => Some(source),
            Self::InitializeDrm { source, .. } => Some(source),
            Self::InitializeGpu { source, .. } => Some(source),
            Self::InspectDrm { source, .. } => Some(source),
            Self::RenderOutput { source, .. } => Some(source),
            Self::FrameSubmitted { source, .. } => Some(source),
            Self::ResumeOutput { source, .. } => Some(source),
            Self::PowerOutput { source, .. } => Some(source),
        }
    }
}

impl NativeBackendError {
    /// the first frame's atomic modeset was rejected before submission
    pub(crate) fn rejected_modeset_output(&self) -> Option<&str> {
        let Self::RenderOutput {
            output,
            source: ScanoutError::Queue(source),
        } = self
        else {
            return None;
        };
        let mut cause = Some(source.as_ref() as &dyn Error);
        while let Some(error) = cause {
            if matches!(
                error.downcast_ref::<DrmError>(),
                Some(DrmError::TestFailed(_))
            ) {
                return Some(output);
            }
            cause = error.source();
        }
        None
    }
}

impl From<OutputConfigError> for NativeBackendError {
    fn from(error: OutputConfigError) -> Self {
        Self::OutputConfig(error)
    }
}

impl From<OutputPlacementError> for NativeBackendError {
    fn from(error: OutputPlacementError) -> Self {
        Self::OutputPlacement(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{NativeBackendError, ScanoutError};
    use smithay::{
        backend::drm::{DrmError, compositor::FrameError},
        reexports::drm::control::from_u32,
    };
    use std::{error::Error, fmt, io};

    #[test]
    fn rejected_modeset_is_specific_to_a_queued_atomic_test() {
        let failed_test = || {
            let crtc = from_u32(63).expect("valid CRTC handle");
            Box::new(FrameError::<io::Error, io::Error, io::Error>::DrmError(
                DrmError::TestFailed(crtc),
            ))
        };
        for (source, expected) in [
            (ScanoutError::Queue(failed_test()), Some("HDMI-A-2")),
            (ScanoutError::Render(failed_test()), None),
            (
                ScanoutError::Queue(Box::new(io::Error::from_raw_os_error(22))),
                None,
            ),
        ] {
            let error = NativeBackendError::RenderOutput {
                output: "HDMI-A-2".into(),
                source,
            };
            assert_eq!(error.rejected_modeset_output(), expected);
        }
    }

    #[derive(Debug)]
    struct WrappedIo(io::Error);

    impl fmt::Display for WrappedIo {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(formatter)
        }
    }

    impl Error for WrappedIo {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn classifies_revoked_drm_access_as_a_session_transition() {
        let revoked =
            ScanoutError::Queue(Box::new(io::Error::from(io::ErrorKind::PermissionDenied)));
        let paused = ScanoutError::Reset(DrmError::DeviceInactive);
        let unrelated = ScanoutError::Queue(Box::new(io::Error::from(io::ErrorKind::BrokenPipe)));

        assert!(revoked.is_session_access_loss());
        assert!(paused.is_session_access_loss());
        assert!(!unrelated.is_session_access_loss());
    }

    #[test]
    fn classifies_busy_queue_failures_as_transient() {
        let would_block = ScanoutError::Queue(Box::new(WrappedIo(io::Error::from(
            io::ErrorKind::WouldBlock,
        ))));
        // the errno a real i915 page flip returned after an output rebuild.
        let busy = ScanoutError::Queue(Box::new(WrappedIo(io::Error::from_raw_os_error(16))));
        assert!(busy.is_transient_queue_failure());
        let interrupted =
            ScanoutError::Queue(Box::new(io::Error::from(io::ErrorKind::Interrupted)));
        let render_would_block =
            ScanoutError::Render(Box::new(io::Error::from(io::ErrorKind::WouldBlock)));

        assert!(would_block.is_transient_queue_failure());
        assert!(!interrupted.is_transient_queue_failure());
        assert!(!render_would_block.is_transient_queue_failure());
    }

    #[test]
    fn retries_out_of_memory_only_for_page_flip_queue_failures() {
        let errno = rustix::io::Errno::NOMEM.raw_os_error();
        let out_of_memory = || Box::new(WrappedIo(io::Error::from_raw_os_error(errno)));

        assert!(ScanoutError::Queue(out_of_memory()).is_transient_queue_failure());
        assert!(!ScanoutError::Render(out_of_memory()).is_transient_queue_failure());
    }
}
