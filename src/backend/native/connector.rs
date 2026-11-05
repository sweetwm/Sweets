use std::path::Path;

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        Device as ControlDevice, Mode, ModeTypeFlags, ResourceHandles,
        connector::{self, State as ConnectorState},
        crtc,
    },
};
use tracing::{debug, info, warn};

use super::{NativeBackendError, output::ConnectorCandidate};

#[derive(Clone, Copy)]
pub(super) enum ConnectorProbe {
    Cached,
    Force,
}

impl ConnectorProbe {
    const fn force(self) -> bool {
        matches!(self, Self::Force)
    }
}

pub(super) fn discover_connectors(
    drm: &DrmDevice,
    device_id: u64,
    path: &Path,
    probe: ConnectorProbe,
) -> Result<Vec<ConnectorCandidate>, NativeBackendError> {
    let resources = drm
        .resource_handles()
        .map_err(|source| NativeBackendError::InspectDrm {
            path: path.to_path_buf(),
            source,
        })?;
    let mut connectors = Vec::new();

    for handle in resources.connectors() {
        let connector = drm
            .get_connector(*handle, probe.force())
            .map_err(|source| NativeBackendError::InspectDrm {
                path: path.to_path_buf(),
                source,
            })?;
        if connector.state() != ConnectorState::Connected {
            continue;
        }
        let Some(default_mode) = select_mode(connector.modes()) else {
            warn!(device_id, connector = ?handle, "connected DRM connector has no modes");
            continue;
        };

        let name = connector_name(&connector);
        log_connector(device_id, path, &name, &connector, default_mode);
        let edid = super::edid::read(drm, *handle, &name);
        let (compatible_crtcs, kernel_crtc) = connector_crtcs(drm, &resources, &connector, path)?;
        connectors.push(ConnectorCandidate {
            handle: *handle,
            identity: edid.identity,
            color: edid.color,
            internal: is_internal(connector.interface()),
            name,
            physical_size_mm: connector.size(),
            subpixel: connector.subpixel().into(),
            modes: connector.modes().to_vec(),
            compatible_crtcs,
            kernel_crtc,
        });
    }

    connectors.sort_by(|first, second| first.name.cmp(&second.name));
    info!(
        device_id,
        ?path,
        connected_connectors = connectors.len(),
        "discovered DRM connectors"
    );
    Ok(connectors)
}

fn connector_crtcs(
    drm: &DrmDevice,
    resources: &ResourceHandles,
    connector: &connector::Info,
    path: &Path,
) -> Result<(Vec<crtc::Handle>, Option<crtc::Handle>), NativeBackendError> {
    let mut compatible = Vec::new();
    let mut kernel_crtc = None;
    for handle in connector.encoders() {
        let encoder =
            drm.get_encoder(*handle)
                .map_err(|source| NativeBackendError::InspectDrm {
                    path: path.to_path_buf(),
                    source,
                })?;
        if Some(*handle) == connector.current_encoder() {
            kernel_crtc = encoder.crtc();
        }
        for crtc in resources.filter_crtcs(encoder.possible_crtcs()) {
            if !compatible.contains(&crtc) {
                compatible.push(crtc);
            }
        }
    }
    let kernel_crtc = kernel_crtc.filter(|crtc| compatible.contains(crtc));
    Ok((compatible, kernel_crtc))
}

fn select_mode(modes: &[Mode]) -> Option<Mode> {
    modes.iter().copied().max_by_key(|mode| {
        let (width, height) = mode.size();
        (
            mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            u32::from(width) * u32::from(height),
            mode.vrefresh(),
        )
    })
}

/// panel built into the machine, which the lid can cover
fn is_internal(interface: connector::Interface) -> bool {
    matches!(
        interface,
        connector::Interface::EmbeddedDisplayPort
            | connector::Interface::LVDS
            | connector::Interface::DSI
            | connector::Interface::DPI
    )
}

fn connector_name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

fn log_connector(
    device_id: u64,
    path: &Path,
    name: &str,
    connector: &connector::Info,
    selected: Mode,
) {
    info!(
        device_id,
        ?path,
        connector = name,
        internal = is_internal(connector.interface()),
        physical_size_mm = ?connector.size(),
        modes = connector.modes().len(),
        selected_mode = %selected.name().to_string_lossy(),
        "connected DRM connector"
    );
    for mode in connector.modes() {
        let (width, height) = mode.size();
        debug!(
            device_id,
            connector = name,
            mode = %mode.name().to_string_lossy(),
            width,
            height,
            refresh_hz = mode.vrefresh(),
            preferred = mode.mode_type().contains(ModeTypeFlags::PREFERRED),
            "available DRM mode"
        );
    }
}
