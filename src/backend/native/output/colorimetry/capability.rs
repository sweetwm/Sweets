use std::collections::HashMap;

use smithay::reexports::drm::control::{Device as ControlDevice, connector};
use tracing::{debug, info};

use super::super::{super::edid::ColorCharacteristics, ConnectorCandidate};

#[derive(PartialEq)]
pub(in crate::backend::native) struct ConnectorColorCapability {
    output: String,
    color: ColorCharacteristics,
    atomic: bool,
    metadata: bool,
    bt2020_rgb: bool,
    bpc_admitted: bool,
}

pub(in crate::backend::native) fn log_capabilities(
    device: &impl ControlDevice,
    atomic: bool,
    candidates: &[ConnectorCandidate],
    known: &mut HashMap<connector::Handle, ConnectorColorCapability>,
) {
    known.retain(|handle, _| {
        candidates
            .iter()
            .any(|candidate| candidate.handle == *handle)
    });
    for candidate in candidates {
        let output = candidate.name.as_str();
        let properties = match super::probe(device, candidate.handle, output) {
            Ok(properties) => properties,
            Err(error) => {
                debug!(output, %error, "failed to probe HDR connector properties");
                known.remove(&candidate.handle);
                continue;
            }
        };
        let capability = ConnectorColorCapability {
            output: candidate.name.clone(),
            color: candidate.color.clone(),
            atomic,
            metadata: properties.metadata.is_some(),
            bt2020_rgb: properties.bt2020_rgb,
            bpc_admitted: properties.bpc_admitted(),
        };
        if known.get(&candidate.handle) == Some(&capability) {
            continue;
        }
        capability.log();
        known.insert(candidate.handle, capability);
    }
}

impl ConnectorColorCapability {
    fn log(&self) {
        let output = self.output.as_str();
        let color = &self.color;
        let pq = color.hdr.as_ref().is_some_and(|hdr| hdr.pq);
        let type1 = color.hdr.as_ref().is_some_and(|hdr| hdr.type1);
        for (present, condition) in [
            (self.atomic, "atomic KMS"),
            (pq, "EDID PQ transfer function"),
            (type1, "EDID static metadata type 1"),
            (self.metadata, "HDR_OUTPUT_METADATA blob property"),
            (self.bt2020_rgb, "Colorspace BT2020_RGB entry"),
            (self.bpc_admitted, "10-bit max bpc limit"),
        ] {
            if !present {
                debug!(output, condition, "HDR signalling prerequisite missing");
            }
        }
        info!(
            output,
            hdr_capable = self.atomic && pq && type1 && self.metadata && self.bt2020_rgb && self.bpc_admitted,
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
}
