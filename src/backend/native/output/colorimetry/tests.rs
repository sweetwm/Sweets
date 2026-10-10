use std::num::NonZeroU32;

use super::{
    super::super::edid::ColorCharacteristics, ColorProperties, ConnectorProperty,
    missing_prerequisites,
};
use crate::backend::native::edid::HdrStaticMetadata;

fn property(current: u64, target: u64) -> ConnectorProperty {
    ConnectorProperty {
        handle: NonZeroU32::MIN.into(),
        current,
        target,
    }
}

#[test]
fn sdr_reset_commits_only_dirty_properties_and_each_alone() {
    let targets = |properties: ColorProperties| {
        properties
            .changes()
            .map(|property| property.target)
            .collect::<Vec<_>>()
    };
    let clean = ColorProperties {
        metadata: Some(property(0, 0)),
        colorspace: Some(property(17, 17)),
        bt2020_rgb: true,
    };
    assert!(targets(clean).is_empty());
    let dirty = ColorProperties {
        metadata: Some(property(231, 0)),
        colorspace: Some(property(9, 17)),
        bt2020_rgb: true,
    };
    assert_eq!(targets(dirty), [0, 17]);
    let blob_only = ColorProperties {
        metadata: Some(property(231, 0)),
        ..ColorProperties::default()
    };
    assert_eq!(targets(blob_only), [0]);
    let colorspace_only = ColorProperties {
        colorspace: Some(property(9, 17)),
        ..ColorProperties::default()
    };
    assert_eq!(targets(colorspace_only), [17]);
}

#[test]
fn a_pq_sink_must_declare_bt2020_rgb_colorimetry() {
    let properties = ColorProperties {
        metadata: Some(property(0, 0)),
        colorspace: Some(property(0, 0)),
        bt2020_rgb: true,
    };
    let mut color = ColorCharacteristics {
        bt2020_ycc: true,
        hdr: Some(HdrStaticMetadata {
            pq: true,
            type1: true,
            max_luminance: None,
            max_frame_average: None,
            min_luminance: None,
        }),
        ..ColorCharacteristics::default()
    };
    assert_eq!(
        missing_prerequisites(&color, true, &properties),
        ["EDID BT2020RGB colorimetry"]
    );
    color.bt2020_rgb = true;
    assert!(missing_prerequisites(&color, true, &properties).is_empty());
    assert_eq!(
        missing_prerequisites(&color, false, &ColorProperties::default()),
        [
            "atomic KMS",
            "HDR_OUTPUT_METADATA blob property",
            "Colorspace BT2020_RGB entry"
        ]
    );
}
