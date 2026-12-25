use std::collections::{HashMap, HashSet};

use smithay::reexports::drm::control::{
    AtomicCommitFlags, Device as ControlDevice, ModeTypeFlags, ResourceHandle,
    atomic::AtomicModeReq, crtc,
};
use tracing::{info, warn};

use super::NativeDrmDevice;
use crate::backend::{
    native::{
        NativeBackendError,
        connector::{ConnectorProbe, discover_connectors},
        error::ScanoutError,
        output::{
            InitialOutputState, NativeOutput, hdr_supported, supports_rgb_range, target_volume,
        },
    },
    output_config::{
        AdvertisedMode, ConnectedOutput, DesiredOutputState, OutputConfigError, OutputHeadSnapshot,
        OutputIdentity,
    },
};

/// what the wlr-output-management protocol shows for a field no monitor gave
const UNKNOWN: &str = "Unknown";

impl NativeDrmDevice {
    pub(in crate::backend::native) fn connected_outputs(
        &self,
        probe: ConnectorProbe,
    ) -> Result<Vec<ConnectedOutput>, NativeBackendError> {
        discover_connectors(&self.drm, self.id, &self.path, probe)?
            .into_iter()
            .map(|candidate| {
                let adaptive_sync_supported =
                    drm_boolean_property(&self.drm, candidate.handle, "vrr_capable")
                        .map_err(|source| NativeBackendError::InspectDrm {
                            path: self.path.clone(),
                            source,
                        })?
                        .unwrap_or(false);
                let rgb_range_supported =
                    supports_rgb_range(&self.drm, candidate.handle).map_err(|source| {
                        NativeBackendError::InspectDrm {
                            path: self.path.clone(),
                            source,
                        }
                    })?;
                let hdr_supported = hdr_supported(&self.drm, &candidate).map_err(|source| {
                    NativeBackendError::InspectDrm {
                        path: self.path.clone(),
                        source,
                    }
                })?;
                let physical_size = candidate.physical_size_mm.unwrap_or_default();
                Ok(ConnectedOutput {
                    physical_size_mm: (
                        physical_size.0.min(i32::MAX as u32) as i32,
                        physical_size.1.min(i32::MAX as u32) as i32,
                    ),
                    identity: OutputIdentity {
                        make: candidate.identity.make.clone(),
                        model: candidate.identity.model.clone(),
                        serial: candidate.identity.serial.clone(),
                    },
                    internal: candidate.internal,
                    name: candidate.name,
                    modes: candidate
                        .modes
                        .into_iter()
                        .map(|mode| {
                            let mode_type = mode.mode_type();
                            let mode = smithay::output::Mode::from(mode);
                            AdvertisedMode {
                                size: (mode.size.w, mode.size.h),
                                refresh_millihertz: mode.refresh,
                                preferred: mode_type.contains(ModeTypeFlags::PREFERRED),
                            }
                        })
                        .collect(),
                    adaptive_sync_supported,
                    rgb_range_supported,
                    hdr_supported,
                })
            })
            .collect()
    }

    pub(in crate::backend::native) fn output_head_snapshots(
        &self,
        desired: &[DesiredOutputState],
        rules: &[sweets_config::MonitorRule],
        power_states: &HashMap<String, bool>,
    ) -> Result<Vec<OutputHeadSnapshot>, NativeBackendError> {
        let candidates =
            discover_connectors(&self.drm, self.id, &self.path, ConnectorProbe::Cached)?;
        candidates
            .into_iter()
            .filter_map(|candidate| {
                let target = desired
                    .iter()
                    .find(|target| target.name == candidate.name)?;
                let active = self
                    .outputs
                    .iter()
                    .find(|output| output.name() == candidate.name);
                let position = active.map_or_else(
                    || {
                        rules
                            .iter()
                            .find(|rule| rule.connector() == Some(candidate.name.as_str()))
                            .and_then(|rule| match rule.position() {
                                Some(sweets_config::MonitorPosition::Absolute(position)) => {
                                    Some(*position)
                                }
                                _ => None,
                            })
                            .unwrap_or_default()
                    },
                    |output| {
                        let location = output.output().current_location();
                        (location.x, location.y)
                    },
                );
                // a gamma ramp over a PQ signal is wrong, so HDR outputs offer no gamma control
                let gamma_size = active
                    .filter(|output| !output.hdr_active())
                    .and_then(|output| self.drm.get_crtc(output.crtc()).ok())
                    .and_then(|info| (info.gamma_length() != 0).then_some(info.gamma_length()));
                let physical_size = candidate.physical_size_mm.unwrap_or_default();
                let make = candidate
                    .identity
                    .make
                    .clone()
                    .unwrap_or_else(|| UNKNOWN.to_owned());
                let model = candidate
                    .identity
                    .model
                    .clone()
                    .unwrap_or_else(|| candidate.name.clone());
                let serial_number = candidate
                    .identity
                    .serial
                    .clone()
                    .unwrap_or_else(|| UNKNOWN.to_owned());
                Some(Ok(OutputHeadSnapshot {
                    description: format!("{make} - {model} - {}", candidate.name),
                    name: candidate.name.clone(),
                    make,
                    model,
                    serial_number,
                    physical_size_mm: (
                        physical_size.0.min(i32::MAX as u32) as i32,
                        physical_size.1.min(i32::MAX as u32) as i32,
                    ),
                    modes: candidate
                        .modes
                        .iter()
                        .copied()
                        .map(|mode| {
                            let mode_type = mode.mode_type();
                            let mode = smithay::output::Mode::from(mode);
                            AdvertisedMode {
                                size: (mode.size.w, mode.size.h),
                                refresh_millihertz: mode.refresh,
                                preferred: mode_type.contains(ModeTypeFlags::PREFERRED),
                            }
                        })
                        .collect(),
                    enabled: active.is_some(),
                    powered: power_states.get(&candidate.name).copied().unwrap_or(true),
                    current_mode: active.map_or(target.mode, NativeOutput::advertised_mode),
                    position,
                    scale: active.map_or(target.scale, NativeOutput::configured_scale),
                    transform: active.map_or(target.transform, NativeOutput::configured_transform),
                    adaptive_sync_supported: target.adaptive_sync_supported,
                    adaptive_sync_mode: active
                        .map_or(target.adaptive_sync_mode, NativeOutput::adaptive_sync_mode),
                    allow_tearing: active.map_or(target.allow_tearing, NativeOutput::allow_tearing),
                    tearing_capability: active.map_or(
                        sweets_ipc::TearingCapability::Unknown,
                        NativeOutput::tearing_capability,
                    ),
                    max_render_time: active
                        .map_or(target.max_render_time, NativeOutput::max_render_time),
                    adaptive_sync: active.is_some_and(NativeOutput::adaptive_sync_enabled),
                    rgb_range: active.map_or(target.rgb_range, NativeOutput::rgb_range),
                    gamma_size,
                    hdr_supported: target.hdr_supported,
                    hdr: active.is_some_and(NativeOutput::hdr_active),
                    hdr_signalling: active.map_or(target.hdr, NativeOutput::hdr_signalling),
                    color_volume: active.filter(|output| output.hdr_active()).map(|output| {
                        if output.hdr_signalling() {
                            target_volume(&candidate.color)
                        } else {
                            crate::color::description::TargetVolume::SYNTHETIC
                        }
                    }),
                    sdr_brightness: active
                        .map_or(target.sdr_brightness, NativeOutput::sdr_brightness),
                    scanout_format: active.map(NativeOutput::scanout_format),
                }))
            })
            .collect()
    }

    pub(in crate::backend::native) fn rebuild_outputs(
        &mut self,
        desired: &[DesiredOutputState],
        preserved_handles: Option<&HashMap<String, smithay::output::Output>>,
        power_states: &HashMap<String, bool>,
        gamma_outputs: &mut HashSet<String>,
        retired_gamma_controls: &mut HashSet<String>,
    ) -> Result<bool, NativeBackendError> {
        let candidates =
            discover_connectors(&self.drm, self.id, &self.path, ConnectorProbe::Cached)?;
        let assignments = allocate_crtcs(&candidates, desired, &self.outputs)?;
        if topology_matches(&candidates, desired, &assignments, &self.outputs) {
            return Ok(false);
        }

        let reusable_names =
            reusable_output_names(&candidates, desired, &assignments, &self.outputs);
        let current_names = self
            .outputs
            .iter()
            .map(|output| output.name().to_owned())
            .collect::<Vec<_>>();
        let retired = retired_output_names(&current_names, &reusable_names);
        for output_name in &retired {
            if gamma_outputs.remove(output_name)
                && let Err(error) = self.set_gamma(output_name, None)
            {
                warn!(
                    output = output_name,
                    %error,
                    "failed to restore identity gamma table before output rebuild"
                );
            }
            retired_gamma_controls.insert(output_name.clone());
        }

        let mut reusable = take_reusable_outputs(&reusable_names, &mut self.outputs);
        let mut outputs = Vec::new();
        for candidate in candidates {
            let Some(target) = desired
                .iter()
                .find(|output| output.name == candidate.name && output.enabled)
            else {
                continue;
            };
            let Some(mode) = drm_mode_for(&candidate, target.mode) else {
                outputs.extend(reusable.into_values());
                self.install_outputs(outputs);
                return Err(NativeBackendError::OutputConfig(
                    OutputConfigError::UnsupportedMode {
                        output: candidate.name,
                        size: (
                            target.mode.size.0.max(0) as u16,
                            target.mode.size.1.max(0) as u16,
                        ),
                    },
                ));
            };
            let Some(crtc) = assigned_crtc(&assignments, &candidate.name) else {
                outputs.extend(reusable.into_values());
                self.install_outputs(outputs);
                return Err(NativeBackendError::NoCrtc {
                    output: candidate.name,
                });
            };
            if let Some(output) = reusable.remove(&candidate.name) {
                outputs.push(output);
                continue;
            }

            let previous = preserved_handles
                .and_then(|handles| handles.get(&candidate.name))
                .cloned();
            let force_hdr_render = self.forced_hdr.contains(&candidate.name);
            match NativeOutput::new(
                &mut self.drm,
                &mut self.gpu,
                candidate,
                (crtc, mode),
                target,
                InitialOutputState {
                    output: previous,
                    powered: power_states.get(&target.name).copied().unwrap_or(true),
                    render_config: self.render_config,
                    force_hdr_render,
                    background: self.background.clone(),
                    artwork: self.artwork.clone(),
                },
            ) {
                Ok(output) => outputs.push(output),
                Err(error) => {
                    outputs.extend(reusable.into_values());
                    self.install_outputs(outputs);
                    // Smithay reports only the last format it tried, which can hide the refusal
                    let source = if self.lost_master() {
                        ScanoutError::SessionAccessLost(Box::new(error))
                    } else {
                        error
                    };
                    return Err(NativeBackendError::ConfigureOutput {
                        output: target.name.clone(),
                        source,
                    });
                }
            }
        }

        self.install_outputs(outputs);
        Ok(true)
    }

    /// whether another session holds DRM, asked with an empty test commit that changes nothing
    pub(in crate::backend::native) fn lost_master(&self) -> bool {
        self.drm
            .atomic_commit(AtomicCommitFlags::TEST_ONLY, AtomicModeReq::new())
            .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
    }

    pub(in crate::backend::native) fn retire_outputs_to_rebuild(
        &mut self,
        desired: &[DesiredOutputState],
        retired_gamma_controls: &mut HashSet<String>,
    ) -> Result<(), NativeBackendError> {
        let candidates =
            discover_connectors(&self.drm, self.id, &self.path, ConnectorProbe::Force)?;
        let assignments = allocate_crtcs(&candidates, desired, &self.outputs)?;
        let reusable = reusable_output_names(&candidates, desired, &assignments, &self.outputs);
        let (kept, retired): (Vec<_>, Vec<_>) = std::mem::take(&mut self.outputs)
            .into_iter()
            .partition(|output| reusable.contains(output.name()));
        for output in &retired {
            info!(
                output = output.name(),
                "rebuilding the output on activation instead of restoring it"
            );
            retired_gamma_controls.insert(output.name().to_owned());
        }
        self.install_outputs(kept);
        Ok(())
    }

    pub(in crate::backend::native) fn validate_crtc_allocation(
        &self,
        desired: &[DesiredOutputState],
    ) -> Result<(), NativeBackendError> {
        let candidates =
            discover_connectors(&self.drm, self.id, &self.path, ConnectorProbe::Cached)?;
        allocate_crtcs(&candidates, desired, &self.outputs).map(|_| ())
    }
}

fn drm_boolean_property(
    device: &smithay::backend::drm::DrmDevice,
    resource: impl ResourceHandle,
    name: &str,
) -> std::io::Result<Option<bool>> {
    for (handle, raw) in device.get_properties(resource)? {
        let info = device.get_property(handle)?;
        if info.name().to_bytes() == name.as_bytes() {
            return Ok(info.value_type().convert_value(raw).as_boolean());
        }
    }
    Ok(None)
}

fn take_reusable_outputs(
    reusable_names: &HashSet<String>,
    current: &mut Vec<NativeOutput>,
) -> HashMap<String, NativeOutput> {
    current
        .drain(..)
        .filter_map(|output| {
            let name = output.name().to_owned();
            reusable_names.contains(&name).then_some((name, output))
        })
        .collect()
}

fn reusable_output_names(
    candidates: &[crate::backend::native::output::ConnectorCandidate],
    desired: &[DesiredOutputState],
    assignments: &[(String, crtc::Handle)],
    current: &[NativeOutput],
) -> HashSet<String> {
    current
        .iter()
        .filter_map(|output| {
            let name = output.name();
            let can_reuse = candidates
                .iter()
                .find(|candidate| candidate.name == name)
                .and_then(|candidate| {
                    let target = desired
                        .iter()
                        .find(|target| target.name == name && target.enabled)?;
                    let mode = drm_mode_for(candidate, target.mode)?;
                    let crtc_matches = assignments
                        .iter()
                        .any(|(assigned, crtc)| assigned == name && *crtc == output.crtc());
                    Some(
                        crtc_matches
                            && output.matches_scanout(
                                candidate,
                                mode,
                                target.rgb_range,
                                target.hdr,
                            ),
                    )
                })
                .unwrap_or(false);
            can_reuse.then(|| name.to_owned())
        })
        .collect()
}

fn retired_output_names(current_names: &[String], reusable_names: &HashSet<String>) -> Vec<String> {
    current_names
        .iter()
        .filter(|name| !reusable_names.contains(name.as_str()))
        .cloned()
        .collect()
}

fn drm_mode_for(
    candidate: &crate::backend::native::output::ConnectorCandidate,
    desired: AdvertisedMode,
) -> Option<smithay::reexports::drm::control::Mode> {
    candidate.modes.iter().copied().find(|mode| {
        let advertised = smithay::output::Mode::from(*mode);
        (advertised.size.w, advertised.size.h) == desired.size
            && advertised.refresh == desired.refresh_millihertz
    })
}

fn allocate_crtcs(
    candidates: &[crate::backend::native::output::ConnectorCandidate],
    desired: &[DesiredOutputState],
    current: &[NativeOutput],
) -> Result<Vec<(String, crtc::Handle)>, NativeBackendError> {
    let enabled = candidates
        .iter()
        .filter(|candidate| {
            desired
                .iter()
                .any(|output| output.name == candidate.name && output.enabled)
        })
        .collect::<Vec<_>>();
    // unmanaged disabled connectors can retain KMS routes inherited at startup
    let occupied = candidates
        .iter()
        .filter(|candidate| {
            !enabled.iter().any(|enabled| enabled.name == candidate.name)
                && !current.iter().any(|output| output.name() == candidate.name)
        })
        .filter_map(|candidate| candidate.kernel_crtc)
        .collect::<Vec<_>>();
    let current = current
        .iter()
        .map(|output| (output.name(), output.crtc()))
        .collect::<Vec<_>>();
    super::crtc::allocate(&enabled, &current, &occupied).ok_or_else(|| NativeBackendError::NoCrtc {
        output: enabled
            .iter()
            .min_by_key(|candidate| candidate.compatible_crtcs.len())
            .map(|candidate| candidate.name.clone())
            .unwrap_or_else(|| "unknown".to_owned()),
    })
}

fn topology_matches(
    candidates: &[crate::backend::native::output::ConnectorCandidate],
    desired: &[DesiredOutputState],
    assignments: &[(String, crtc::Handle)],
    current: &[NativeOutput],
) -> bool {
    let enabled_count = desired
        .iter()
        .filter(|output| {
            output.enabled
                && candidates
                    .iter()
                    .any(|candidate| candidate.name == output.name)
        })
        .count();
    current.len() == enabled_count
        && current.iter().all(|output| {
            let Some(candidate) = candidates
                .iter()
                .find(|candidate| candidate.name == output.name())
            else {
                return false;
            };
            let Some(target) = desired
                .iter()
                .find(|target| target.name == output.name() && target.enabled)
            else {
                return false;
            };
            let Some(mode) = drm_mode_for(candidate, target.mode) else {
                return false;
            };
            assigned_crtc(assignments, output.name()) == Some(output.crtc())
                && output.matches_scanout(candidate, mode, target.rgb_range, target.hdr)
        })
}

fn assigned_crtc(
    assignments: &[(String, crtc::Handle)],
    output_name: &str,
) -> Option<crtc::Handle> {
    assignments
        .iter()
        .find_map(|(name, crtc)| (name == output_name).then_some(*crtc))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::retired_output_names;

    #[test]
    fn output_rebuild_retires_only_non_reusable_connectors() {
        let current = ["DP-1", "DP-2", "DP-4"].map(str::to_owned);
        let reusable = ["DP-1", "DP-2"]
            .into_iter()
            .map(str::to_owned)
            .collect::<HashSet<_>>();

        assert_eq!(retired_output_names(&current, &reusable), ["DP-4"]);
    }
}
