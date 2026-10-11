//! Connector colour signalling: advertised HDR prerequisites, and the SDR reset
//! that clears HDR state inherited from another DRM master

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, property,
    },
};
use tracing::{debug, info, warn};

use super::{super::edid::ColorCharacteristics, ConnectorCandidate};

struct ConnectorProperty {
    handle: property::Handle,
    current: property::RawValue,
    target: property::RawValue,
}

#[derive(Default)]
struct ColorProperties {
    metadata: Option<ConnectorProperty>,
    colorspace: Option<ConnectorProperty>,
    /// `Colorspace` can also signal BT.2020 RGB
    bt2020_rgb: bool,
}

impl ColorProperties {
    fn changes(&self) -> impl Iterator<Item = &ConnectorProperty> {
        self.metadata
            .iter()
            .chain(&self.colorspace)
            .filter(|property| property.current != property.target)
    }
}

/// Logs the HDR prerequisites and resets SDR signalling; call before the scanout surface exists.
pub(super) fn prepare(device: &DrmDevice, candidate: &ConnectorCandidate) {
    let output = candidate.name.as_str();
    match probe(device, candidate.handle, output) {
        Ok(properties) => {
            log_capability(output, &candidate.color, device.is_atomic(), &properties);
            reset(device, candidate.handle, output, &properties);
        }
        Err(error) => warn!(output, %error, "failed to probe connector colour properties"),
    }
}

/// whether the connector advertises every HDR10 signalling prerequisite, without logging
pub(in crate::backend::native) fn hdr_supported(
    device: &DrmDevice,
    candidate: &ConnectorCandidate,
) -> std::io::Result<bool> {
    let properties = probe(device, candidate.handle, &candidate.name)?;
    Ok(missing_prerequisites(&candidate.color, device.is_atomic(), &properties).is_empty())
}

/// Call after reacquiring the seat, before rendering resumes.
pub(super) fn restore_sdr(device: &DrmDevice, connector: connector::Handle, output: &str) {
    match probe(device, connector, output) {
        Ok(properties) => reset(device, connector, output, &properties),
        Err(error) => warn!(output, %error, "failed to probe connector colour properties"),
    }
}

/// i915 treats these properties as a modeset, so commit only what differs
fn reset(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    properties: &ColorProperties,
) {
    let mut changes = properties.changes().peekable();
    if changes.peek().is_none() {
        return;
    }
    if !device.is_atomic() {
        debug!(output, "skipping SDR colour reset on a legacy DRM device");
        return;
    }
    let mut request = AtomicModeReq::new();
    for property in changes {
        request.add_raw_property(connector.into(), property.handle, property.target);
    }
    match device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request) {
        Ok(()) => info!(output, "restored SDR connector colour signalling"),
        Err(error) => warn!(output, %error, "failed to restore SDR connector colour signalling"),
    }
}

fn probe(
    device: &impl ControlDevice,
    connector: connector::Handle,
    output: &str,
) -> std::io::Result<ColorProperties> {
    let mut properties = ColorProperties::default();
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
                let value = |wanted: &[u8]| {
                    entries
                        .iter()
                        .find(|entry| entry.name().to_bytes() == wanted)
                        .map(property::EnumValue::value)
                };
                let Some(default) = value(b"Default") else {
                    debug!(output, "connector Colorspace enum has no Default entry");
                    continue;
                };
                properties.bt2020_rgb = value(b"BT2020_RGB").is_some();
                properties.colorspace = Some(ConnectorProperty {
                    handle,
                    current,
                    target: default,
                });
            }
            _ => {
                debug!(output, property = ?info.name(), "connector colour property has an unexpected type");
            }
        }
    }
    Ok(properties)
}

/// advertised HDR10 signalling prerequisites the connector lacks; none says
/// nothing about how the panel actually shows HDR
fn missing_prerequisites(
    color: &ColorCharacteristics,
    atomic: bool,
    properties: &ColorProperties,
) -> Vec<&'static str> {
    let hdr = color.hdr.as_ref();
    [
        (atomic, "atomic KMS"),
        (hdr.is_some_and(|hdr| hdr.pq), "EDID PQ transfer function"),
        (
            hdr.is_some_and(|hdr| hdr.type1),
            "EDID static metadata type 1",
        ),
        (color.bt2020_rgb, "EDID BT2020RGB colorimetry"),
        (
            properties.metadata.is_some(),
            "HDR_OUTPUT_METADATA blob property",
        ),
        (properties.bt2020_rgb, "Colorspace BT2020_RGB entry"),
    ]
    .into_iter()
    .filter_map(|(present, condition)| (!present).then_some(condition))
    .collect()
}

fn log_capability(
    output: &str,
    color: &ColorCharacteristics,
    atomic: bool,
    properties: &ColorProperties,
) {
    let missing = missing_prerequisites(color, atomic, properties);
    for condition in &missing {
        debug!(output, condition, "HDR signalling prerequisite missing");
    }
    let hdr = color.hdr.as_ref();
    info!(
        output,
        hdr_capable = missing.is_empty(),
        pq = hdr.is_some_and(|hdr| hdr.pq),
        static_metadata_type1 = hdr.is_some_and(|hdr| hdr.type1),
        bt2020_colorimetry = color.bt2020_rgb,
        bt2020_ycc = color.bt2020_ycc,
        max_luminance = ?hdr.and_then(|hdr| hdr.max_luminance),
        max_frame_average = ?hdr.and_then(|hdr| hdr.max_frame_average),
        min_luminance = ?hdr.and_then(|hdr| hdr.min_luminance),
        "inspected connector HDR signalling support"
    );
    debug!(
        output,
        chromaticities = ?color.chromaticities,
        "EDID display chromaticities (red, green, blue, white)"
    );
}

#[cfg(test)]
mod tests;
