use sweets_ipc::{SwitchKind, SwitchSnapshot, SwitchState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SwitchUpdate {
    Initial,
    Duplicate,
    Transition,
}

#[derive(Debug, Default)]
pub(super) struct SwitchStateTracker {
    initializing: bool,
    lid: Option<SwitchState>,
    tablet_mode: Option<SwitchState>,
}

impl SwitchStateTracker {
    pub(super) fn initializing() -> Self {
        Self {
            initializing: true,
            ..Self::default()
        }
    }

    pub(super) fn finish_initialization(&mut self) {
        self.initializing = false;
    }

    pub(super) fn update(&mut self, kind: SwitchKind, state: SwitchState) -> SwitchUpdate {
        let slot = match kind {
            SwitchKind::Lid => &mut self.lid,
            SwitchKind::TabletMode => &mut self.tablet_mode,
        };
        let previous = slot.replace(state);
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
        if let Some(state) = self.lid {
            switches.push(SwitchSnapshot {
                kind: SwitchKind::Lid,
                state,
            });
        }
        if let Some(state) = self.tablet_mode {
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

    use super::{SwitchStateTracker, SwitchUpdate};

    #[test]
    fn initialization_is_silent_and_later_transitions_are_deduplicated() {
        let mut states = SwitchStateTracker::initializing();
        assert_eq!(
            states.update(SwitchKind::Lid, SwitchState::On),
            SwitchUpdate::Initial
        );
        states.finish_initialization();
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
