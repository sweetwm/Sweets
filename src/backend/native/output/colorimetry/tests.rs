use std::num::NonZeroU32;

use super::{
    super::super::edid::ColorCharacteristics, ColorProperties, ConnectorProperty, MaxBpc,
    kernel_release_at_least, missing_prerequisites,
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
        bt2020_rgb: Some(9),
        ..ColorProperties::default()
    };
    assert!(targets(clean).is_empty());
    let dirty = ColorProperties {
        metadata: Some(property(231, 0)),
        colorspace: Some(property(9, 17)),
        bt2020_rgb: Some(9),
        ..ColorProperties::default()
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
        bt2020_rgb: Some(9),
        ..ColorProperties::default()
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
        missing_prerequisites(&color, true, true, &properties),
        ["EDID BT2020RGB colorimetry"]
    );
    color.bt2020_rgb = true;
    assert!(missing_prerequisites(&color, true, true, &properties).is_empty());
    assert_eq!(
        missing_prerequisites(&color, false, false, &ColorProperties::default()),
        [
            "atomic KMS",
            "Linux 6.11 or later for i915",
            "HDR_OUTPUT_METADATA blob property",
            "Colorspace BT2020_RGB entry"
        ]
    );
}

#[test]
fn hdr_needs_a_ten_bit_limit_it_can_reach_except_through_mst() {
    let properties = |current, max, mutable, mst| ColorProperties {
        max_bpc: Some(MaxBpc {
            handle: NonZeroU32::MIN.into(),
            current,
            min: 6,
            max,
            mutable,
        }),
        mst,
        ..ColorProperties::default()
    };
    for (current, max, mutable, mst, admitted, raised) in [
        (10, 16, false, false, true, false),
        (8, 16, true, false, true, true),
        (8, 16, false, false, false, true),
        (8, 8, true, false, false, true),
        (8, 8, false, true, true, false),
    ] {
        let properties = properties(current, max, mutable, mst);
        assert_eq!(
            properties.admits_ten_bits(),
            admitted,
            "{current} {max} {mutable} {mst}"
        );
        assert_eq!(
            properties.max_bpc_raise().is_some(),
            raised,
            "{current} {max} {mutable} {mst}"
        );
    }
    assert!(ColorProperties::default().admits_ten_bits());
}

#[test]
fn kernel_floor_compares_major_and_minor_numerically() {
    for (release, admitted) in [
        ("6.10.14-arch1-1", false),
        ("6.9", false),
        ("5.15.0", false),
        ("6.11.0", true),
        ("6.12-rc1", true),
        ("7.2.9", true),
        ("unknown", true),
    ] {
        assert_eq!(
            kernel_release_at_least(release, (6, 11)),
            admitted,
            "{release}"
        );
    }
}
