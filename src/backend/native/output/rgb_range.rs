//! The kernel's `Broadcast RGB` connector property

use std::ffi::CString;

use smithay::{
    backend::drm::DrmDevice,
    reexports::drm::control::{
        AtomicCommitFlags, Device as ControlDevice, atomic::AtomicModeReq, connector, property,
    },
};
use sweets_config::RgbRange;
use tracing::{info, warn};

use super::super::error::ScanoutError;

const PROPERTY_NAME: &[u8] = b"Broadcast RGB";

struct BroadcastRgb {
    handle: property::Handle,
    current: property::RawValue,
    entries: Vec<(property::RawValue, CString)>,
}

impl BroadcastRgb {
    fn value_of(&self, range: RgbRange) -> Option<property::RawValue> {
        let name = kernel_name(range);
        self.entries
            .iter()
            .find_map(|(value, entry)| (entry.as_bytes() == name).then_some(*value))
    }

    fn name_of(&self, value: property::RawValue) -> String {
        self.entries
            .iter()
            .find(|(entry, _)| *entry == value)
            .map_or_else(
                || format!("unknown value {value}"),
                |(_, name)| name.to_string_lossy().into_owned(),
            )
    }
}

/// Whether the connector lets Sweets choose between full and limited range
pub(in crate::backend::native) fn supports_rgb_range(
    device: &DrmDevice,
    connector: connector::Handle,
) -> std::io::Result<bool> {
    Ok(find(device, connector)?.is_some_and(|property| {
        [RgbRange::Full, RgbRange::Limited]
            .into_iter()
            .all(|range| property.value_of(range).is_some())
    }))
}

/// Writes `range` to the connector when it differs from the kernel's value
pub(super) fn apply_rgb_range(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    range: RgbRange,
) -> Result<(), ScanoutError> {
    match write_rgb_range(device, connector, output, range) {
        Err(error) if range == RgbRange::Auto => {
            warn!(
                output,
                %error,
                "failed to restore the automatic connector RGB range"
            );
            Ok(())
        }
        result => result,
    }
}

fn write_rgb_range(
    device: &DrmDevice,
    connector: connector::Handle,
    output: &str,
    range: RgbRange,
) -> Result<(), ScanoutError> {
    let failed = |source: std::io::Error| ScanoutError::RgbRange(Box::new(source));
    let Some(property) = find(device, connector).map_err(failed)? else {
        return unsupported(range);
    };
    let Some(target) = property.value_of(range) else {
        return unsupported(range);
    };
    if property.current == target {
        return Ok(());
    }
    if device.is_atomic() {
        let mut request = AtomicModeReq::new();
        request.add_raw_property(connector.into(), property.handle, target);
        device.atomic_commit(AtomicCommitFlags::ALLOW_MODESET, request)
    } else {
        device.set_property(connector, property.handle, target)
    }
    .map_err(failed)?;
    info!(
        output,
        previous = property.name_of(property.current),
        rgb_range = ?range,
        "changed connector RGB range"
    );
    Ok(())
}

fn unsupported(range: RgbRange) -> Result<(), ScanoutError> {
    if range == RgbRange::Auto {
        Ok(())
    } else {
        Err(ScanoutError::RgbRangeUnsupported)
    }
}

fn find(device: &DrmDevice, connector: connector::Handle) -> std::io::Result<Option<BroadcastRgb>> {
    for (handle, current) in device.get_properties(connector)? {
        let info = device.get_property(handle)?;
        if info.name().to_bytes() != PROPERTY_NAME {
            continue;
        }
        let property::ValueType::Enum(values) = info.value_type() else {
            return Ok(None);
        };
        let entries = values
            .values()
            .1
            .iter()
            .map(|entry| (entry.value(), entry.name().to_owned()))
            .collect();
        return Ok(Some(BroadcastRgb {
            handle,
            current,
            entries,
        }));
    }
    Ok(None)
}

/// The enum names i915, xe and vc4 register for this property
fn kernel_name(range: RgbRange) -> &'static [u8] {
    match range {
        RgbRange::Auto => b"Automatic",
        RgbRange::Full => b"Full",
        RgbRange::Limited => b"Limited 16:235",
    }
}
