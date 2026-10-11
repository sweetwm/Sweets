//! Connector colour signalling: advertised HDR prerequisites, HDR10 admission,
//! and the SDR reset that clears HDR state inherited from another DRM master

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::{
        Device as BasicDevice,
        control::{
            AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, property,
        },
    },
};
use tracing::{debug, info, warn};

use super::{super::edid::ColorCharacteristics, ConnectorCandidate};

mod metadata;

pub(in crate::backend::native) use metadata::{Infoframe, infoframe};

/// the depth HDR10 needs; a `max bpc` below it would cut the link to 8 bits
const HDR_BPC: u64 = 10;

struct ConnectorProperty {
    handle: property::Handle,
    current: property::RawValue,
    target: property::RawValue,
}

#[derive(Clone, Copy)]
struct MaxBpc {
    handle: property::Handle,
    current: u64,
    min: u64,
    max: u64,
    mutable: bool,
}

#[derive(Default)]
struct ColorProperties {
    metadata: Option<ConnectorProperty>,
    colorspace: Option<ConnectorProperty>,
    /// the `Colorspace` value that signals BT.2020 RGB
    bt2020_rgb: Option<property::RawValue>,
    max_bpc: Option<MaxBpc>,
    /// an MST connector keeps its limit: deeper colour is often broken through docks
    mst: bool,
}

impl ColorProperties {
    fn changes(&self) -> impl Iterator<Item = &ConnectorProperty> {
        self.metadata
            .iter()
            .chain(&self.colorspace)
            .filter(|property| property.current != property.target)
    }

    /// the `max bpc` HDR has to write, if the current limit is too low
    fn max_bpc_raise(&self) -> Option<MaxBpc> {
        self.max_bpc
            .filter(|bpc| !self.mst && bpc.current < HDR_BPC)
    }

    fn admits_ten_bits(&self) -> bool {
        self.max_bpc_raise()
            .is_none_or(|bpc| bpc.mutable && bpc.max >= HDR_BPC)
    }
}

/// what an HDR admission wrote beyond the colour properties, so a later
/// construction failure can put it back
pub(super) struct HdrRollback {
    max_bpc: Option<(property::Handle, u64)>,
}

/// logs the HDR prerequisites, then signals `hdr` or resets SDR; call before the scanout surface exists
pub(super) fn prepare(
    device: &DrmDevice,
    candidate: &ConnectorCandidate,
    hdr: Option<&Infoframe>,
) -> Result<Option<HdrRollback>, std::io::Error> {
    let output = candidate.name.as_str();
    let properties = match probe(device, candidate.handle, output) {
        Ok(properties) => properties,
        Err(error) if hdr.is_none() => {
            warn!(output, %error, "failed to probe connector colour properties");
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    log_capability(output, &candidate.color, device, &properties);
    match hdr {
        Some(metadata) => {
            write_hdr(device, candidate.handle, output, &properties, metadata).map(Some)
        }
        None => {
            reset(device, candidate.handle, output, &properties);
            Ok(None)
        }
    }
}

/// what the EDID says the panel can show, for the output's image description
pub(in crate::backend::native) fn target_volume(
    color: &ColorCharacteristics,
) -> crate::color::description::TargetVolume {
    let point = |[x, y]: [f32; 2]| [f64::from(x), f64::from(y)];
    let hdr = color.hdr.as_ref();
    crate::color::description::TargetVolume {
        primaries: color
            .chromaticities
            .map(|[red, green, blue, white]| crate::color::Primaries {
                red: point(red),
                green: point(green),
                blue: point(blue),
                white: point(white),
            }),
        max_luminance: hdr.and_then(|hdr| hdr.max_luminance),
        max_frame_average: hdr.and_then(|hdr| hdr.max_frame_average),
    }
}

/// whether the connector advertises every HDR10 signalling prerequisite, without logging
pub(in crate::backend::native) fn hdr_supported(
    device: &DrmDevice,
    candidate: &ConnectorCandidate,
) -> std::io::Result<bool> {
    let properties = probe(device, candidate.handle, &candidate.name)?;
    Ok(missing_prerequisites(
        &candidate.color,
        device.is_atomic(),
        kernel_admits_hdr(device),
        &properties,
    )
    .is_empty())
}

/// rewrites the output's signalling after another session may have changed it;
/// call after reacquiring the seat, before rendering resumes
pub(super) fn restore(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    hdr: Option<&Infoframe>,
) -> std::io::Result<()> {
    match hdr {
        Some(metadata) => {
            let properties = probe(device, connector, output)?;
            write_hdr(device, connector, output, &properties, metadata).map(drop)
        }
        None => {
            restore_sdr(device, connector, output);
            Ok(())
        }
    }
}

/// call only where no page flip can be in flight
pub(super) fn restore_sdr(device: &DrmDevice, connector: connector::Handle, output: &str) {
    match probe(device, connector, output) {
        Ok(properties) => reset(device, connector, output, &properties),
        Err(error) => warn!(output, %error, "failed to probe connector colour properties"),
    }
}

/// undoes an admission that failed after its connector write
pub(super) fn roll_back(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    rollback: HdrRollback,
) {
    let result = probe(device, connector, output).and_then(|properties| {
        let mut request = AtomicModeReq::new();
        for property in properties.changes() {
            request.add_raw_property(connector.into(), property.handle, property.target);
        }
        if let Some((handle, value)) = rollback.max_bpc {
            request.add_raw_property(connector.into(), handle, value);
        }
        device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
    });
    match result {
        Ok(()) => info!(output, "rolled back HDR connector signalling"),
        Err(error) => warn!(
            output,
            %error,
            "failed to roll back HDR connector signalling; the monitor may still expect HDR"
        ),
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

/// one modeset commit; the blob is compared by bytes so an unchanged restart writes nothing
fn write_hdr(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    properties: &ColorProperties,
    metadata: &Infoframe,
) -> std::io::Result<HdrRollback> {
    let (Some(blob_property), Some(colorspace), Some(bt2020_rgb)) = (
        properties.metadata.as_ref(),
        properties.colorspace.as_ref(),
        properties.bt2020_rgb,
    ) else {
        return Err(std::io::Error::other(
            "the connector no longer offers HDR colour properties",
        ));
    };
    if !properties.admits_ten_bits() {
        return Err(std::io::Error::other(
            "the connector max bpc cannot be raised to 10",
        ));
    }
    let unchanged_blob = blob_property.current != 0
        && device.get_property_blob(blob_property.current)? == metadata.as_slice();
    let blob = if unchanged_blob {
        None
    } else {
        Some(property::RawValue::from(
            device.create_property_blob(metadata)?,
        ))
    };
    let mut request = AtomicModeReq::new();
    if let Some(blob) = blob {
        request.add_raw_property(connector.into(), blob_property.handle, blob);
    }
    if colorspace.current != bt2020_rgb {
        request.add_raw_property(connector.into(), colorspace.handle, bt2020_rgb);
    }
    let raise = properties.max_bpc_raise();
    if let Some(bpc) = raise {
        request.add_raw_property(
            connector.into(),
            bpc.handle,
            HDR_BPC.max(bpc.min).min(bpc.max),
        );
    }
    let changed = blob.is_some() || colorspace.current != bt2020_rgb || raise.is_some();
    let result = if changed {
        device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
    } else {
        Ok(())
    };
    // the connector state keeps its own reference once committed
    if let Some(blob) = blob
        && let Err(error) = device.destroy_property_blob(blob)
    {
        warn!(output, %error, "failed to release the HDR metadata blob");
    }
    result?;
    if properties.mst && properties.max_bpc.is_some_and(|bpc| bpc.current < HDR_BPC) {
        info!(
            output,
            "keeping the max bpc limit on an MST connector; the link may stay 8-bit"
        );
    }
    info!(
        output,
        changed,
        max_bpc = ?raise.map(|bpc| HDR_BPC.max(bpc.min).min(bpc.max)),
        infoframe = ?metadata,
        "signalling HDR10 on the connector"
    );
    Ok(HdrRollback {
        max_bpc: raise.map(|bpc| (bpc.handle, bpc.current)),
    })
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
        match (name, info.value_type()) {
            (b"PATH", _) => properties.mst = current != 0,
            (b"max bpc", property::ValueType::UnsignedRange(min, max)) => {
                properties.max_bpc = Some(MaxBpc {
                    handle,
                    current,
                    min,
                    max,
                    mutable: info.mutable(),
                });
            }
            (b"Colorspace" | b"HDR_OUTPUT_METADATA", _) if !info.mutable() => {
                debug!(output, property = ?info.name(), "connector colour property is immutable");
            }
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
                properties.bt2020_rgb = value(b"BT2020_RGB");
                properties.colorspace = Some(ConnectorProperty {
                    handle,
                    current,
                    target: default,
                });
            }
            (b"Colorspace" | b"HDR_OUTPUT_METADATA" | b"max bpc", _) => {
                debug!(output, property = ?info.name(), "connector colour property has an unexpected type");
            }
            _ => {}
        }
    }
    Ok(properties)
}

/// i915 `Colorspace` handling was broken before Linux 6.11 (found by KWin)
fn kernel_admits_hdr(device: &impl BasicDevice) -> bool {
    let i915 = device
        .get_driver()
        .is_ok_and(|driver| driver.name() == "i915");
    !i915
        || kernel_release_at_least(
            &rustix::system::uname().release().to_string_lossy(),
            (6, 11),
        )
}

/// an unreadable release admits, so a vendor suffix never disables HDR
fn kernel_release_at_least(release: &str, floor: (u32, u32)) -> bool {
    let mut numbers = release
        .split(|character: char| !character.is_ascii_digit())
        .map(str::parse::<u32>);
    match (numbers.next(), numbers.next()) {
        (Some(Ok(major)), Some(Ok(minor))) => (major, minor) >= floor,
        _ => true,
    }
}

/// advertised HDR10 signalling prerequisites the connector lacks; none says
/// nothing about how the panel actually shows HDR
fn missing_prerequisites(
    color: &ColorCharacteristics,
    atomic: bool,
    kernel: bool,
    properties: &ColorProperties,
) -> Vec<&'static str> {
    let hdr = color.hdr.as_ref();
    [
        (atomic, "atomic KMS"),
        (kernel, "Linux 6.11 or later for i915"),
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
        (
            properties.bt2020_rgb.is_some(),
            "Colorspace BT2020_RGB entry",
        ),
        (
            properties.admits_ten_bits(),
            "a max bpc limit of 10 or more",
        ),
    ]
    .into_iter()
    .filter_map(|(present, condition)| (!present).then_some(condition))
    .collect()
}

fn log_capability(
    output: &str,
    color: &ColorCharacteristics,
    device: &DrmDevice,
    properties: &ColorProperties,
) {
    let missing = missing_prerequisites(
        color,
        device.is_atomic(),
        kernel_admits_hdr(device),
        properties,
    );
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
