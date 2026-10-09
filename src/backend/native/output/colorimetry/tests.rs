use std::num::NonZeroU32;

use super::{ConnectorColorProperties, ConnectorProperty};

fn property(current: u64, target: u64) -> ConnectorProperty {
    ConnectorProperty {
        handle: NonZeroU32::MIN.into(),
        current,
        target,
    }
}

#[test]
fn clean_sdr_properties_need_no_commit() {
    let properties = ConnectorColorProperties {
        metadata: Some(property(0, 0)),
        colorspace: Some(property(17, 17)),
        ..ConnectorColorProperties::default()
    };
    assert_eq!(properties.changes().count(), 0);
}

#[test]
fn dirty_properties_reset_together_to_the_named_default_and_zero_blob() {
    let properties = ConnectorColorProperties {
        metadata: Some(property(231, 0)),
        colorspace: Some(property(9, 17)),
        ..ConnectorColorProperties::default()
    };
    assert_eq!(
        properties
            .changes()
            .map(|property| property.target)
            .collect::<Vec<_>>(),
        [0, 17]
    );
}

#[test]
fn either_property_can_be_reset_without_the_other() {
    for properties in [
        ConnectorColorProperties {
            metadata: Some(property(231, 0)),
            ..ConnectorColorProperties::default()
        },
        ConnectorColorProperties {
            colorspace: Some(property(9, 0)),
            ..ConnectorColorProperties::default()
        },
    ] {
        assert_eq!(properties.changes().count(), 1);
    }
    assert_eq!(ConnectorColorProperties::default().changes().count(), 0);
}

#[test]
fn max_bpc_requires_a_ten_bit_limit_and_can_keep_an_immutable_sufficient_value() {
    for (current, max, writable, admitted) in [
        (8, 8, true, false),
        (8, 12, false, false),
        (8, 12, true, true),
        (10, 12, false, true),
    ] {
        let properties = ConnectorColorProperties {
            bpc: Some((NonZeroU32::MIN.into(), current, max, writable)),
            ..Default::default()
        };
        assert_eq!(properties.bpc_admitted(), admitted);
    }
    assert!(ConnectorColorProperties::default().bpc_admitted());
}
