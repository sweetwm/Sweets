use std::{collections::HashMap, path::PathBuf};

use sweets_ipc::{SwitchKind, SwitchSnapshot, SwitchState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SwitchUpdate {
    Initial,
    Duplicate,
    Transition,
}

/// last known states of one switch device, kept while libinput has removed it
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct SwitchStates {
    lid: Option<SwitchState>,
    tablet_mode: Option<SwitchState>,
}

impl SwitchStates {
    fn slot(&mut self, kind: SwitchKind) -> &mut Option<SwitchState> {
        match kind {
            SwitchKind::Lid => &mut self.lid,
            SwitchKind::TabletMode => &mut self.tablet_mode,
        }
    }

    pub(super) fn is_empty(self) -> bool {
        self.lid.is_none() && self.tablet_mode.is_none()
    }

    pub(super) fn lid(self) -> Option<SwitchState> {
        self.lid
    }
}

/// a shut lid whose device libinput removed because the session lost its devices.
///
/// a VT switch takes the lid away before the session pauses, and it is still shut then. A
/// device that is really gone has no syspath left, and must not keep a panel dark.
pub(super) fn shut_lid_away(retained: &HashMap<PathBuf, SwitchStates>) -> Option<SwitchState> {
    retained
        .iter()
        .any(|(path, states)| states.lid() == Some(SwitchState::On) && path.exists())
        .then_some(SwitchState::On)
}

#[derive(Debug, Default)]
pub(super) struct SwitchStateTracker {
    initializing: bool,
    states: SwitchStates,
    /// states from before libinput removed and re-added this device
    retained: Option<SwitchStates>,
}

impl SwitchStateTracker {
    pub(super) fn initializing() -> Self {
        Self {
            initializing: true,
            ..Self::default()
        }
    }

    /// a re-added device whose admission reports are compared with retained
    pub(super) fn resumed(retained: SwitchStates) -> Self {
        Self {
            initializing: true,
            retained: Some(retained),
            ..Self::default()
        }
    }

    pub(super) fn is_initializing(&self) -> bool {
        self.initializing
    }

    pub(super) fn states(&self) -> SwitchStates {
        self.states
    }

    /// the lid state this device has reported, seeded during admission
    pub(super) fn lid(&self) -> Option<SwitchState> {
        self.states.lid()
    }

    /// ends admission and returns every retained switch that changed meanwhile
    pub(super) fn finish_initialization(&mut self) -> Vec<(SwitchKind, SwitchState)> {
        if !std::mem::take(&mut self.initializing) {
            return Vec::new();
        }
        let Some(mut retained) = self.retained.take() else {
            return Vec::new();
        };
        let mut changed = Vec::new();
        for kind in [SwitchKind::Lid, SwitchKind::TabletMode] {
            let Some(previous) = *retained.slot(kind) else {
                continue;
            };
            let current = *self.states.slot(kind).get_or_insert(SwitchState::Off);
            if current != previous {
                changed.push((kind, current));
            }
        }
        changed
    }

    pub(super) fn update(&mut self, kind: SwitchKind, state: SwitchState) -> SwitchUpdate {
        let previous = self.states.slot(kind).replace(state);
        if self.initializing {
            return SwitchUpdate::Initial;
        }
        match previous {
            Some(previous) if previous == state => SwitchUpdate::Duplicate,
            // libinput defines Off as the default and emits no initial Off
            // report. The first later On event is therefore a real transition.
            None if state == SwitchState::Off => SwitchUpdate::Duplicate,
            Some(_) | None => SwitchUpdate::Transition,
        }
    }

    pub(super) fn snapshots(&self) -> Vec<SwitchSnapshot> {
        let mut switches = Vec::with_capacity(2);
        if let Some(state) = self.states.lid {
            switches.push(SwitchSnapshot {
                kind: SwitchKind::Lid,
                state,
            });
        }
        if let Some(state) = self.states.tablet_mode {
            switches.push(SwitchSnapshot {
                kind: SwitchKind::TabletMode,
                state,
            });
        }
        switches
    }
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{SwitchKind, SwitchSnapshot, SwitchState};

    use super::{SwitchStateTracker, SwitchUpdate, shut_lid_away};

    #[test]
    fn initialization_is_silent_and_later_transitions_are_deduplicated() {
        let mut states = SwitchStateTracker::initializing();
        assert_eq!(
            states.update(SwitchKind::Lid, SwitchState::On),
            SwitchUpdate::Initial
        );
        assert!(states.is_initializing());
        states.finish_initialization();
        assert!(!states.is_initializing());
        assert_eq!(
            states.update(SwitchKind::Lid, SwitchState::On),
            SwitchUpdate::Duplicate
        );
        assert_eq!(
            states.update(SwitchKind::Lid, SwitchState::Off),
            SwitchUpdate::Transition
        );
        assert_eq!(
            states.update(SwitchKind::Lid, SwitchState::Off),
            SwitchUpdate::Duplicate
        );
        assert_eq!(
            states.snapshots(),
            [SwitchSnapshot {
                kind: SwitchKind::Lid,
                state: SwitchState::Off,
            }]
        );
    }

    #[test]
    fn a_readded_device_reports_what_changed_while_it_was_away() {
        let mut before = SwitchStateTracker::initializing();
        before.finish_initialization();
        before.update(SwitchKind::Lid, SwitchState::On);

        // opened while suspended: libinput re-adds the lid and reports nothing
        let mut opened = SwitchStateTracker::resumed(before.states());
        assert_eq!(
            opened.finish_initialization(),
            [(SwitchKind::Lid, SwitchState::Off)]
        );
        assert_eq!(
            opened.snapshots(),
            [SwitchSnapshot {
                kind: SwitchKind::Lid,
                state: SwitchState::Off,
            }]
        );
        assert!(opened.finish_initialization().is_empty(), "reported twice");

        // still closed: the admission report matches, so nothing fires
        let mut unchanged = SwitchStateTracker::resumed(before.states());
        assert_eq!(
            unchanged.update(SwitchKind::Lid, SwitchState::On),
            SwitchUpdate::Initial
        );
        assert!(unchanged.finish_initialization().is_empty());
    }

    #[test]
    fn only_a_shut_lid_that_still_exists_counts_while_its_device_is_away() {
        let away = |path: &str, state| {
            let mut lid = SwitchStateTracker::initializing();
            lid.update(SwitchKind::Lid, state);
            shut_lid_away(&[(path.into(), lid.states())].into())
        };
        assert_eq!(away("/", SwitchState::On), Some(SwitchState::On));
        assert_eq!(away("/", SwitchState::Off), None);
        assert_eq!(away("/no/such/lid", SwitchState::On), None);
    }

    #[test]
    fn an_unreported_default_off_state_still_allows_the_first_on_transition() {
        let mut states = SwitchStateTracker::initializing();
        states.finish_initialization();
        assert_eq!(
            states.update(SwitchKind::TabletMode, SwitchState::On),
            SwitchUpdate::Transition
        );
        assert_eq!(
            states.update(SwitchKind::TabletMode, SwitchState::Off),
            SwitchUpdate::Transition
        );
    }
}
