use smithay::reexports::drm::control::crtc;
use std::collections::{HashMap, HashSet};

use tracing::warn;

use super::NativeDrmDevice;
use crate::backend::native::{
    NativeBackendError,
    connector::{ConnectorProbe, discover_connectors},
    error::ScanoutError,
    output::{ConnectorCandidate, PreviousColor, hdr_capability},
};

impl NativeDrmDevice {
    pub(in crate::backend::native) fn prepare_color_release(&mut self) {
        for output in &mut self.outputs {
            if let Err(error) = output.suspend_color(&self.drm) {
                warn!(output=output.name(),%error,"failed to clear HDR signalling before seat release");
            }
        }
    }

    pub(in crate::backend::native) fn cancel_color_release(&mut self) {
        if let Err(error) = self.restore_output_colors() {
            warn!(%error,"failed to restore output colour after refused VT switch");
        }
    }

    pub(super) fn capture_hdr_colors(
        &self,
        candidates: &[ConnectorCandidate],
        desired: &[crate::backend::output_config::DesiredOutputState],
        reusable: &HashSet<String>,
        assignments: &[(String, crtc::Handle)],
    ) -> Result<HashMap<String, PreviousColor>, NativeBackendError> {
        let mut colors = HashMap::new();
        for candidate in candidates {
            if reusable.contains(&candidate.name)
                || !desired
                    .iter()
                    .any(|target| target.name == candidate.name && target.enabled && target.hdr)
            {
                continue;
            }
            let Some(crtc) = assignments
                .iter()
                .find_map(|(name, crtc)| (name == &candidate.name).then_some(*crtc))
            else {
                continue;
            };
            let previous =
                PreviousColor::capture(&self.drm, candidate.handle, crtc, &candidate.name)
                    .map_err(|error| NativeBackendError::ConfigureOutput {
                        output: candidate.name.clone(),
                        source: ScanoutError::Hdr(Box::new(error)),
                    })?;
            colors.insert(candidate.name.clone(), previous);
        }
        Ok(colors)
    }

    pub(super) fn restore_output_colors(&mut self) -> Result<(), NativeBackendError> {
        let candidates = if self.outputs.iter().any(|output| output.hdr_configured()) {
            discover_connectors(&self.drm, self.id, &self.path, ConnectorProbe::Force)?
        } else {
            Vec::new()
        };
        for output in &mut self.outputs {
            let capability = candidates
                .iter()
                .find(|candidate| candidate.name == output.name())
                .map(|candidate| hdr_capability(&self.drm, self.drm.is_atomic(), candidate))
                .transpose()
                .map_err(|error| NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source: ScanoutError::Hdr(Box::new(error)),
                })?
                .flatten();
            output
                .restore_color(&self.drm, capability)
                .map_err(|source| NativeBackendError::ResumeOutput {
                    output: output.name().to_owned(),
                    source,
                })?;
        }
        Ok(())
    }
}
