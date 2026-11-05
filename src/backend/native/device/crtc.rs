use smithay::reexports::drm::control::crtc;

use crate::backend::native::output::ConnectorCandidate;

pub(super) fn allocate(
    candidates: &[&ConnectorCandidate],
    current: &[(&str, crtc::Handle)],
    occupied: &[crtc::Handle],
) -> Option<Vec<(String, crtc::Handle)>> {
    let mut candidates = candidates.to_vec();
    candidates.sort_by_key(|candidate| candidate.compatible_crtcs.len());
    let mut assignments = Vec::new();
    // reserve existing routes before a newly connected output can take one
    for candidate in &candidates {
        if let Some(crtc) = preferred(candidate, current)
            && !assignments.iter().any(|(_, assigned)| *assigned == crtc)
        {
            assignments.push((candidate.name.clone(), crtc));
        }
    }
    if assign(&candidates, current, occupied, 0, &mut assignments) {
        return Some(assignments);
    }
    // a constrained new output may require moving an existing route
    assignments.clear();
    assign(&candidates, current, occupied, 0, &mut assignments).then_some(assignments)
}

fn preferred(
    candidate: &ConnectorCandidate,
    current: &[(&str, crtc::Handle)],
) -> Option<crtc::Handle> {
    current
        .iter()
        .find_map(|(name, crtc)| (*name == candidate.name).then_some(*crtc))
        .filter(|crtc| candidate.compatible_crtcs.contains(crtc))
        .or(candidate.kernel_crtc)
        .filter(|crtc| candidate.compatible_crtcs.contains(crtc))
}

fn assign(
    candidates: &[&ConnectorCandidate],
    current: &[(&str, crtc::Handle)],
    occupied: &[crtc::Handle],
    index: usize,
    assignments: &mut Vec<(String, crtc::Handle)>,
) -> bool {
    let Some(candidate) = candidates.get(index) else {
        return true;
    };
    if assignments.iter().any(|(name, _)| *name == candidate.name) {
        return assign(candidates, current, occupied, index + 1, assignments);
    }
    let preferred = preferred(candidate, current);
    let mut crtcs = candidate.compatible_crtcs.clone();
    crtcs.sort_by_key(|crtc| (Some(*crtc) != preferred, occupied.contains(crtc)));
    for crtc in crtcs {
        if assignments.iter().any(|(_, assigned)| *assigned == crtc) {
            continue;
        }
        assignments.push((candidate.name.clone(), crtc));
        if assign(candidates, current, occupied, index + 1, assignments) {
            return true;
        }
        assignments.pop();
    }
    false
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use smithay::{output::Subpixel, reexports::drm::control::connector};

    use super::*;

    fn handle(value: u32) -> crtc::Handle {
        NonZeroU32::new(value).expect("test CRTC is nonzero").into()
    }

    fn candidate(name: &str, crtcs: &[u32], kernel: Option<u32>) -> ConnectorCandidate {
        ConnectorCandidate {
            handle: connector::Handle::from(NonZeroU32::new(1).expect("test connector is nonzero")),
            name: name.to_owned(),
            identity: Default::default(),
            color: Default::default(),
            internal: false,
            physical_size_mm: None,
            subpixel: Subpixel::Unknown,
            modes: Vec::new(),
            compatible_crtcs: crtcs.iter().copied().map(handle).collect(),
            kernel_crtc: kernel.map(handle),
        }
    }

    #[test]
    fn startup_keeps_the_enabled_connectors_inherited_route() {
        let output = candidate("DP-2", &[151, 269, 387], Some(269));
        assert_eq!(
            allocate(&[&output], &[], &[]),
            Some(vec![("DP-2".into(), handle(269))])
        );
    }

    #[test]
    fn cleared_target_route_uses_a_crtc_not_driving_unmanaged_connectors() {
        let output = candidate("DP-2", &[151, 269, 387], None);
        assert_eq!(
            allocate(&[&output], &[], &[handle(151), handle(387)]),
            Some(vec![("DP-2".into(), handle(269))])
        );
    }

    #[test]
    fn new_output_does_not_take_an_existing_outputs_route() {
        let new = candidate("DP-1", &[151, 269], None);
        let existing = candidate("DP-2", &[151, 269], Some(151));
        let result = allocate(&[&new, &existing], &[], &[]).expect("both outputs fit");
        assert!(result.contains(&("DP-2".into(), handle(151))));
        assert!(result.contains(&("DP-1".into(), handle(269))));
    }

    #[test]
    fn constrained_output_can_force_an_existing_route_to_move() {
        let existing = candidate("DP-1", &[151, 269], Some(151));
        let new = candidate("DP-2", &[151], None);
        let result =
            allocate(&[&existing, &new], &[], &[]).expect("remapping enables both outputs");
        assert!(result.contains(&("DP-1".into(), handle(269))));
        assert!(result.contains(&("DP-2".into(), handle(151))));
    }

    #[test]
    fn owned_route_wins_over_kernel_observation_and_stale_routes_are_ignored() {
        let output = candidate("DP-2", &[151, 269], Some(269));
        assert_eq!(
            allocate(&[&output], &[("DP-2", handle(151))], &[]),
            Some(vec![("DP-2".into(), handle(151))])
        );
        let stale = candidate("DP-2", &[269], Some(387));
        assert_eq!(
            allocate(&[&stale], &[("DP-2", handle(151))], &[]),
            Some(vec![("DP-2".into(), handle(269))])
        );
    }
}
