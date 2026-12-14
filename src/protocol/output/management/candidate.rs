use std::collections::HashMap;

use smithay::reexports::wayland_server::{WEnum, protocol::wl_output::Transform as WlTransform};

use super::PendingHead;
use crate::backend::OutputHeadSnapshot;

pub(in crate::protocol) fn rules_for_configuration(
    snapshot: &[OutputHeadSnapshot],
    pending: HashMap<String, PendingHead>,
) -> Option<Vec<sweets_config::MonitorRule>> {
    if pending.len() != snapshot.len() || pending.values().any(|head| head.invalid) {
        return None;
    }
    let mut rules = pending
        .into_iter()
        .map(|(name, head)| {
            // keep settings that the output-management protocol cannot express
            let current = snapshot.iter().find(|current| current.name == name);
            let rgb_range = current.map(|current| current.rgb_range);
            let sdr_brightness = current.map(|current| current.sdr_brightness);
            let hdr = current.map(|current| current.hdr_signalling);
            sweets_config::MonitorRule::new(
                name,
                head.enabled.then_some(head.position),
                Some((
                    u16::try_from(head.mode.size.0).ok()?,
                    u16::try_from(head.mode.size.1).ok()?,
                )),
                Some(head.mode.refresh_millihertz),
                Some(head.scale.units()),
                Some(head.transform),
                Some(head.enabled),
            )
            .map(|rule| {
                rule.with_max_render_time(current.and_then(|current| current.max_render_time))
                    .with_adaptive_sync(Some(head.adaptive_sync))
                    .with_allow_tearing(current.map(|head| head.allow_tearing))
                    .with_rgb_range(rgb_range)
                    .with_hdr(hdr)
                    .with_sdr_brightness(sdr_brightness)
            })
        })
        .collect::<Option<Vec<_>>>()?;
    rules.sort_by(|first, second| first.connector().cmp(&second.connector()));
    Some(rules)
}

pub(crate) fn rules_from_heads(
    snapshot: &[OutputHeadSnapshot],
) -> Option<Vec<sweets_config::MonitorRule>> {
    let pending = snapshot
        .iter()
        .map(|head| {
            (
                head.name.clone(),
                PendingHead {
                    enabled: head.enabled,
                    position: head.position,
                    mode: head.current_mode,
                    scale: head.scale,
                    transform: head.transform,
                    adaptive_sync: head.adaptive_sync_mode,
                    invalid: false,
                },
            )
        })
        .collect();
    rules_for_configuration(snapshot, pending)
}

pub(in crate::protocol) fn protocol_scale(scale: f64) -> Option<sweets_config::MonitorScale> {
    if !scale.is_finite() {
        return None;
    }
    let units = (scale * f64::from(sweets_config::FRACTIONAL_SCALE_DENOMINATOR)).round();
    if !(0.0..=f64::from(u16::MAX)).contains(&units) {
        return None;
    }
    sweets_config::MonitorScale::from_units(units as u16)
}

pub(in crate::protocol) fn protocol_transform(
    transform: WEnum<WlTransform>,
) -> Option<sweets_config::MonitorTransform> {
    match transform {
        WEnum::Value(WlTransform::Normal) => Some(sweets_config::MonitorTransform::Normal),
        WEnum::Value(WlTransform::_90) => Some(sweets_config::MonitorTransform::Rotate90),
        WEnum::Value(WlTransform::_180) => Some(sweets_config::MonitorTransform::Rotate180),
        WEnum::Value(WlTransform::_270) => Some(sweets_config::MonitorTransform::Rotate270),
        WEnum::Value(WlTransform::Flipped) => Some(sweets_config::MonitorTransform::Flipped),
        WEnum::Value(WlTransform::Flipped90) => Some(sweets_config::MonitorTransform::Flipped90),
        WEnum::Value(WlTransform::Flipped180) => Some(sweets_config::MonitorTransform::Flipped180),
        WEnum::Value(WlTransform::Flipped270) => Some(sweets_config::MonitorTransform::Flipped270),
        WEnum::Unknown(_) | WEnum::Value(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{protocol_scale, rules_for_configuration};
    use crate::backend::{AdvertisedMode, OutputHeadSnapshot};

    use super::super::PendingHead;

    #[test]
    fn protocol_scale_uses_config_bounds_and_fractional_units() {
        assert_eq!(protocol_scale(1.25).map(|scale| scale.units()), Some(150));
        assert!(protocol_scale(0.0).is_none());
        assert!(protocol_scale(16.1).is_none());
        assert!(protocol_scale(f64::NAN).is_none());
    }

    #[test]
    fn untouched_head_keeps_what_the_protocol_cannot_express() {
        let mode = AdvertisedMode {
            size: (2_560, 1_440),
            refresh_millihertz: 143_912,
            preferred: true,
        };
        let mut snapshot = [OutputHeadSnapshot {
            name: "DP-1".to_owned(),
            description: "Display".to_owned(),
            make: "Example".to_owned(),
            model: "VRR".to_owned(),
            serial_number: "1".to_owned(),
            physical_size_mm: (600, 340),
            modes: vec![mode],
            enabled: true,
            powered: true,
            current_mode: mode,
            position: (0, 0),
            scale: sweets_config::MonitorScale::default(),
            transform: sweets_config::MonitorTransform::Normal,
            adaptive_sync_supported: true,
            adaptive_sync_mode: sweets_config::AdaptiveSyncMode::OnDemand,
            adaptive_sync: false,
            allow_tearing: true,
            tearing_capability: sweets_ipc::TearingCapability::Unsupported,
            max_render_time: sweets_config::MaxRenderTime::new(3),
            rgb_range: sweets_config::RgbRange::Full,
            gamma_size: None,
            hdr_supported: true,
            hdr: true,
            hdr_signalling: true,
            color_volume: None,
            sdr_brightness: sweets_config::SdrBrightness::new(120).expect("in range"),
            scanout_format: None,
        }];
        let pending = HashMap::from([(
            "DP-1".to_owned(),
            PendingHead {
                enabled: true,
                mode,
                position: (0, 0),
                scale: sweets_config::MonitorScale::default(),
                transform: sweets_config::MonitorTransform::Normal,
                adaptive_sync: sweets_config::AdaptiveSyncMode::OnDemand,
                invalid: false,
            },
        )]);

        let rules = rules_for_configuration(&snapshot, pending.clone())
            .unwrap_or_else(|| panic!("valid pending output state must resolve"));
        assert_eq!(
            rules[0].adaptive_sync(),
            Some(sweets_config::AdaptiveSyncMode::OnDemand)
        );
        assert_eq!(rules[0].allow_tearing(), Some(true));
        assert_eq!(rules[0].rgb_range(), Some(sweets_config::RgbRange::Full));
        assert_eq!(
            rules[0]
                .sdr_brightness()
                .map(sweets_config::SdrBrightness::nits),
            Some(120)
        );
        assert_eq!(rules[0].hdr(), Some(true));
        assert_eq!(
            rules[0]
                .max_render_time()
                .map(sweets_config::MaxRenderTime::milliseconds),
            Some(3)
        );

        // the debug render is not a request: carrying it would make the rule reject itself
        snapshot[0].hdr_signalling = false;
        let rules = rules_for_configuration(&snapshot, pending)
            .unwrap_or_else(|| panic!("valid pending output state must resolve"));
        assert_eq!(rules[0].hdr(), Some(false));
    }
}
