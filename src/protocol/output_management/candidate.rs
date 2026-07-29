use std::collections::HashMap;

use smithay::reexports::wayland_server::{WEnum, protocol::wl_output::Transform as WlTransform};

use super::PendingHead;
use crate::backend::OutputHeadSnapshot;

pub(super) fn rules_for_configuration(
    snapshot: &[OutputHeadSnapshot],
    pending: HashMap<String, PendingHead>,
) -> Option<(Vec<sweets_config::MonitorRule>, bool)> {
    if pending.len() != snapshot.len() || pending.values().any(|head| head.invalid) {
        return None;
    }
    let rebuilds_output = pending.iter().any(|(name, head)| {
        snapshot
            .iter()
            .find(|snapshot| snapshot.name == *name)
            .is_none_or(|snapshot| {
                head.enabled != snapshot.enabled
                    || (head.enabled && head.mode != snapshot.current_mode)
            })
    });
    let mut rules = pending
        .into_iter()
        .map(|(name, head)| {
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
        })
        .collect::<Option<Vec<_>>>()?;
    rules.sort_by(|first, second| first.name().cmp(second.name()));
    Some((rules, rebuilds_output))
}

pub(super) fn protocol_scale(scale: f64) -> Option<sweets_config::MonitorScale> {
    if !scale.is_finite() {
        return None;
    }
    let units = (scale * f64::from(sweets_config::FRACTIONAL_SCALE_DENOMINATOR)).round();
    if !(0.0..=f64::from(u16::MAX)).contains(&units) {
        return None;
    }
    sweets_config::MonitorScale::from_units(units as u16)
}

pub(super) fn protocol_transform(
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
    use super::protocol_scale;

    #[test]
    fn protocol_scale_uses_config_bounds_and_fractional_units() {
        assert_eq!(protocol_scale(1.25).map(|scale| scale.units()), Some(150));
        assert!(protocol_scale(0.0).is_none());
        assert!(protocol_scale(16.1).is_none());
        assert!(protocol_scale(f64::NAN).is_none());
    }
}
