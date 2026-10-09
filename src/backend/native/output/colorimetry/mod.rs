//! Connector colour signalling; SDR clears state inherited from another session.

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, property,
    },
};
use tracing::{debug, info, warn};

use super::super::edid::ColorCharacteristics;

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
}

impl ConnectorColorProperties {
    fn changes(&self) -> impl Iterator<Item = &ConnectorProperty> {
        self.metadata
            .iter()
            .chain(self.colorspace.iter())
            .filter(|property| property.current != property.target)
    }
}

pub(in crate::backend::native) fn log_capability(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    color: &ColorCharacteristics,
) {
    let properties = match probe(device, connector, output) {
        Ok(properties) => properties,
        Err(error) => {
            debug!(output, %error, "failed to probe HDR connector properties");
            ConnectorColorProperties::default()
        }
    };
    let pq = color.hdr.as_ref().is_some_and(|hdr| hdr.pq);
    let type1 = color.hdr.as_ref().is_some_and(|hdr| hdr.type1);
    for (present, condition) in [
        (device.is_atomic(), "atomic KMS"),
        (pq, "EDID PQ transfer function"),
        (type1, "EDID static metadata type 1"),
        (
            properties.metadata.is_some(),
            "HDR_OUTPUT_METADATA blob property",
        ),
        (properties.bt2020_rgb, "Colorspace BT2020_RGB entry"),
    ] {
        if !present {
            debug!(output, condition, "HDR signalling prerequisite missing");
        }
    }
    info!(
        output,
        hdr_capable = device.is_atomic() && pq && type1 && properties.metadata.is_some() && properties.bt2020_rgb,
        pq,
        static_metadata_type1 = type1,
        bt2020_colorimetry = color.bt2020_rgb,
        bt2020_ycc = color.bt2020_ycc,
        max_luminance = ?color.hdr.as_ref().and_then(|hdr| hdr.max_luminance),
        max_frame_average = ?color.hdr.as_ref().and_then(|hdr| hdr.max_frame_average),
        min_luminance = ?color.hdr.as_ref().and_then(|hdr| hdr.min_luminance),
        "inspected connector HDR signalling support"
    );
    debug!(output, chromaticities = ?color.chromaticities, "EDID display chromaticities (red, green, blue, white)");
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

fn write_sdr(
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

#[cfg(test)]
mod tests;
