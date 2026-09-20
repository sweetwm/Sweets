//! what a shut lid asks of the outputs built into the machine

/// what the lid currently asks of internal panels
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum PanelPolicy {
    #[default]
    Unchanged,
    DisableInternal,
}

/// one output as the lid policy sees it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PanelState {
    pub(crate) internal: bool,
    pub(crate) enabled: bool,
}

/// what the policy did, so the caller can say why a panel stayed on
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum PanelOutcome {
    /// nothing to do: the lid is open or no enabled internal panel is present
    #[default]
    Untouched,
    Disabled,
    KeptAsLastOutput,
}

/// takes every internal panel out of the topology while the lid is shut
pub(crate) fn apply_panel_policy(policy: PanelPolicy, states: &mut [PanelState]) -> PanelOutcome {
    if policy == PanelPolicy::Unchanged {
        return PanelOutcome::Untouched;
    }
    if !states.iter().any(|state| state.internal && state.enabled) {
        return PanelOutcome::Untouched;
    }
    if !states.iter().any(|state| !state.internal && state.enabled) {
        return PanelOutcome::KeptAsLastOutput;
    }
    for state in states.iter_mut().filter(|state| state.internal) {
        state.enabled = false;
    }
    PanelOutcome::Disabled
}

#[cfg(test)]
mod tests {
    use super::{PanelOutcome, PanelPolicy, PanelState, apply_panel_policy};

    fn state(internal: bool, enabled: bool) -> PanelState {
        PanelState { internal, enabled }
    }

    #[test]
    fn a_shut_lid_disables_the_panel_beside_an_external_monitor() {
        let mut states = [state(true, true), state(false, true)];
        assert_eq!(
            apply_panel_policy(PanelPolicy::DisableInternal, &mut states),
            PanelOutcome::Disabled
        );
        assert_eq!(states, [state(true, false), state(false, true)]);
    }

    #[test]
    fn the_last_enabled_output_survives_a_shut_lid() {
        let mut states = [state(true, true), state(false, false)];
        assert_eq!(
            apply_panel_policy(PanelPolicy::DisableInternal, &mut states),
            PanelOutcome::KeptAsLastOutput
        );
        assert_eq!(states, [state(true, true), state(false, false)]);
    }

    #[test]
    fn an_open_lid_and_an_already_disabled_panel_change_nothing() {
        let mut open = [state(true, true), state(false, true)];
        assert_eq!(
            apply_panel_policy(PanelPolicy::Unchanged, &mut open),
            PanelOutcome::Untouched
        );
        assert_eq!(open, [state(true, true), state(false, true)]);

        let mut ruled_off = [state(true, false), state(false, true)];
        assert_eq!(
            apply_panel_policy(PanelPolicy::DisableInternal, &mut ruled_off),
            PanelOutcome::Untouched
        );
        assert_eq!(ruled_off, [state(true, false), state(false, true)]);
    }

    #[test]
    fn every_internal_panel_goes_together() {
        let mut states = [state(true, true), state(true, true), state(false, true)];
        assert_eq!(
            apply_panel_policy(PanelPolicy::DisableInternal, &mut states),
            PanelOutcome::Disabled
        );
        assert_eq!(
            states,
            [state(true, false), state(true, false), state(false, true)]
        );
    }
}
