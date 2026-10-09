//! Connector colour signalling; SDR clears state inherited from another session.

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, property,
    },
};
use tracing::{debug, info, warn};

pub(super) mod capability;
mod metadata;
pub(super) mod transition;

struct ConnectorProperty {
    handle: property::Handle,
    current: property::RawValue,
    target: property::RawValue,
}

#[derive(Default)]
struct ConnectorColorProperties {
    metadata: Option<ConnectorProperty>,
    colorspace: Option<ConnectorProperty>,
    bt2020_rgb: bool,
    hdr_colorspace: Option<property::RawValue>,
    bpc: Option<(property::Handle, u64, u64, bool)>,
}

impl ConnectorColorProperties {
    fn bpc_admitted(&self) -> bool {
        self.bpc
            .is_none_or(|(_, current, max, writable)| max >= 10 && (current >= 10 || writable))
    }

    fn changes(&self) -> impl Iterator<Item = &ConnectorProperty> {
        self.metadata
            .iter()
            .chain(self.colorspace.iter())
            .filter(|property| property.current != property.target)
    }
}

/// Call only before creating scanout or after reacquiring the seat, before rendering resumes.
pub(super) fn restore_sdr(device: &DrmDevice, connector: connector::Handle, output: &str) {
    if !device.is_atomic() {
        debug!(output, "skipping SDR colour reset on a legacy DRM device");
        return;
    }
    if let Err(error) = write_sdr(device, connector, output) {
        warn!(output, %error, "failed to restore SDR connector colour signalling");
    }
}

pub(super) fn write_sdr(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
) -> std::io::Result<()> {
    let properties = probe(device, connector, output)?;
    let mut changes = properties.changes().peekable();
    if changes.peek().is_none() {
        return Ok(());
    }
    let mut request = AtomicModeReq::new();
    for property in changes {
        request.add_raw_property(connector.into(), property.handle, property.target);
    }
    device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)?;
    info!(output, "restored SDR connector colour signalling");
    Ok(())
}

fn probe(
    device: &impl ControlDevice,
    connector: connector::Handle,
    output: &str,
) -> std::io::Result<ConnectorColorProperties> {
    let mut properties = ConnectorColorProperties::default();
    for (handle, current) in device.get_properties(connector)? {
        let info = device.get_property(handle)?;
        let name = info.name().to_bytes();
        if name == b"max bpc" {
            if let property::ValueType::UnsignedRange(min, max) = info.value_type() {
                properties.bpc = Some((handle, current, max, info.mutable() && min <= 10));
            } else {
                properties.bpc = Some((handle, current, 0, false));
            }
            continue;
        }
        if !matches!(name, b"Colorspace" | b"HDR_OUTPUT_METADATA") {
            continue;
        }
        if !info.mutable() {
            debug!(output, property = ?info.name(), "connector colour property is immutable");
            continue;
        }
        match (name, info.value_type()) {
            (b"HDR_OUTPUT_METADATA", property::ValueType::Blob) => {
                properties.metadata = Some(ConnectorProperty {
                    handle,
                    current,
                    target: 0,
                });
            }
            (b"Colorspace", property::ValueType::Enum(values)) => {
                let entries = values.values().1;
                properties.bt2020_rgb = entries
                    .iter()
                    .any(|entry| entry.name().to_bytes() == b"BT2020_RGB");
                properties.hdr_colorspace = entries
                    .iter()
                    .find(|entry| entry.name().to_bytes() == b"BT2020_RGB")
                    .map(|entry| entry.value());
                if let Some(default) = entries
                    .iter()
                    .find(|entry| entry.name().to_bytes() == b"Default")
                {
                    properties.colorspace = Some(ConnectorProperty {
                        handle,
                        current,
                        target: default.value(),
                    });
                } else {
                    debug!(output, "connector Colorspace enum has no Default entry");
                }
            }
            _ => {
                debug!(output, property = ?info.name(), "connector colour property has an unexpected type")
            }
        }
    }
    Ok(properties)
}

pub(in crate::backend::native) fn hdr_capability(
    device: &impl ControlDevice,
    atomic: bool,
    candidate: &super::ConnectorCandidate,
) -> std::io::Result<Option<crate::color::HdrCapability>> {
    let properties = probe(device, candidate.handle, &candidate.name)?;
    let Some(hdr) = &candidate.color.hdr else {
        return Ok(None);
    };
    let bpc_ok = properties.bpc_admitted();
    Ok((atomic
        && hdr.pq
        && hdr.type1
        && properties.metadata.is_some()
        && properties.colorspace.is_some()
        && properties.hdr_colorspace.is_some()
        && bpc_ok)
        .then_some(crate::color::HdrCapability {
            chromaticities: candidate.color.chromaticities,
            max_luminance: hdr.max_luminance,
            max_frame_average: hdr.max_frame_average,
            min_luminance: hdr.min_luminance,
        }))
}

#[cfg(test)]
mod tests;
