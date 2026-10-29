use crate::input::InputOrigin;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::input) enum CursorHiddenBy {
    /// an accepted automatic follow moved the pointer
    Follow,
    /// a physical key press was observed
    KeyPress,
    /// the pointer rested for `cursor.inactive_timeout`
    Inactivity,
    /// an explicit hide action owns visibility until show or physical pointer input
    Manual,
}

/// which hide policies the accepted configuration currently enables
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::input) struct CursorHidePolicies {
    pub(in crate::input) follow: bool,
    pub(in crate::input) key_press: bool,
    pub(in crate::input) inactivity: bool,
}

impl CursorHidePolicies {
    fn enables(self, cause: CursorHiddenBy) -> bool {
        match cause {
            CursorHiddenBy::Follow => self.follow,
            CursorHiddenBy::KeyPress => self.key_press,
            CursorHiddenBy::Inactivity => self.inactivity,
            CursorHiddenBy::Manual => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::input) enum CursorVisibility {
    #[default]
    Visible,
    Hidden(CursorHiddenBy),
}

impl CursorVisibility {
    pub(in crate::input) fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden(_))
    }

    /// stable diagnostic spelling naming which policy owns the current state
    pub(in crate::input) fn log_name(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden(CursorHiddenBy::Follow) => "hidden_after_follow",
            Self::Hidden(CursorHiddenBy::KeyPress) => "hidden_after_key_press",
            Self::Hidden(CursorHiddenBy::Inactivity) => "hidden_after_inactivity",
            Self::Hidden(CursorHiddenBy::Manual) => "hidden_manually",
        }
    }

    pub(in crate::input) fn manually_hidden() -> Self {
        Self::Hidden(CursorHiddenBy::Manual)
    }

    pub(in crate::input) fn after_follow(self, hide_when_following: bool) -> Self {
        if hide_when_following && self != Self::manually_hidden() {
            Self::Hidden(CursorHiddenBy::Follow)
        } else {
            // A non-hiding follow clears only the hide it owns.
            self.revealed_from(CursorHiddenBy::Follow)
        }
    }

    pub(in crate::input) fn after_key_press(self, hide_on_key_press: bool) -> Self {
        if hide_on_key_press && self != Self::manually_hidden() {
            Self::Hidden(CursorHiddenBy::KeyPress)
        } else {
            // typing never reveals. Only physical pointer input does
            self
        }
    }

    pub(in crate::input) fn after_inactivity(self, inactivity_enabled: bool) -> Self {
        if inactivity_enabled && self != Self::manually_hidden() {
            Self::Hidden(CursorHiddenBy::Inactivity)
        } else {
            // a deadline the policy no longer owns must not act
            self
        }
    }

    pub(in crate::input) fn after_pointer_activity(self, origin: InputOrigin) -> Self {
        if origin == InputOrigin::Physical {
            Self::Visible
        } else {
            self
        }
    }

    pub(in crate::input) fn after_policy_change(self, policies: CursorHidePolicies) -> Self {
        match self {
            Self::Hidden(cause) if !policies.enables(cause) => Self::Visible,
            visibility => visibility,
        }
    }

    fn revealed_from(self, cause: CursorHiddenBy) -> Self {
        if self == Self::Hidden(cause) {
            Self::Visible
        } else {
            self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CursorHiddenBy, CursorHidePolicies, CursorVisibility, InputOrigin};

    const FOLLOW: CursorVisibility = CursorVisibility::Hidden(CursorHiddenBy::Follow);
    const KEY_PRESS: CursorVisibility = CursorVisibility::Hidden(CursorHiddenBy::KeyPress);
    const INACTIVITY: CursorVisibility = CursorVisibility::Hidden(CursorHiddenBy::Inactivity);
    const ALL: CursorHidePolicies = CursorHidePolicies {
        follow: true,
        key_press: true,
        inactivity: true,
    };

    fn without(cause: CursorHiddenBy) -> CursorHidePolicies {
        CursorHidePolicies {
            follow: cause != CursorHiddenBy::Follow,
            key_press: cause != CursorHiddenBy::KeyPress,
            inactivity: cause != CursorHiddenBy::Inactivity,
        }
    }

    #[test]
    fn follow_hiding_survives_virtual_input_until_physical_pointer_activity() {
        let hidden = CursorVisibility::Visible.after_follow(true);
        assert!(hidden.is_hidden());
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualPointer)
                .is_hidden()
        );
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualKeyboard)
                .is_hidden()
        );
        assert_eq!(
            hidden.after_pointer_activity(InputOrigin::Physical),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn key_press_hiding_survives_virtual_input_until_physical_pointer_activity() {
        let hidden = CursorVisibility::Visible.after_key_press(true);
        assert_eq!(hidden, KEY_PRESS);
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualKeyboard)
                .is_hidden()
        );
        assert_eq!(
            hidden.after_pointer_activity(InputOrigin::Physical),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn inactivity_hiding_ends_on_physical_pointer_activity() {
        let hidden = CursorVisibility::Visible.after_inactivity(true);
        assert_eq!(hidden, INACTIVITY);
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualPointer)
                .is_hidden()
        );
        assert_eq!(
            hidden.after_pointer_activity(InputOrigin::Physical),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn disabled_key_press_hiding_never_reveals() {
        assert_eq!(FOLLOW.after_key_press(false), FOLLOW);
        assert_eq!(
            CursorVisibility::Visible.after_key_press(false),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn a_disabled_inactivity_deadline_never_hides_or_reveals() {
        assert_eq!(
            CursorVisibility::Visible.after_inactivity(false),
            CursorVisibility::Visible
        );
        assert_eq!(KEY_PRESS.after_inactivity(false), KEY_PRESS);
    }

    #[test]
    fn follow_without_hiding_retains_another_cause() {
        assert_eq!(KEY_PRESS.after_follow(false), KEY_PRESS);
        assert_eq!(INACTIVITY.after_follow(false), INACTIVITY);
        assert_eq!(FOLLOW.after_follow(false), CursorVisibility::Visible);
    }

    #[test]
    fn manual_hiding_survives_automatic_causes_and_policy_removal() {
        let manual = CursorVisibility::manually_hidden();
        let hidden = manual
            .after_follow(true)
            .after_key_press(true)
            .after_inactivity(true)
            .after_follow(false)
            .after_pointer_activity(InputOrigin::VirtualPointer)
            .after_policy_change(CursorHidePolicies {
                follow: false,
                key_press: false,
                inactivity: false,
            });
        assert_eq!(hidden, manual);
        assert_eq!(
            hidden.after_pointer_activity(InputOrigin::Physical),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn disabling_one_policy_reveals_only_its_own_hide() {
        for (hidden, cause) in [
            (FOLLOW, CursorHiddenBy::Follow),
            (KEY_PRESS, CursorHiddenBy::KeyPress),
            (INACTIVITY, CursorHiddenBy::Inactivity),
        ] {
            assert_eq!(
                hidden.after_policy_change(without(cause)),
                CursorVisibility::Visible,
                "{cause:?} must reveal when its own policy is disabled"
            );
            assert_eq!(
                hidden.after_policy_change(ALL),
                hidden,
                "{cause:?} must survive while its own policy is enabled"
            );
            for other in [
                CursorHiddenBy::Follow,
                CursorHiddenBy::KeyPress,
                CursorHiddenBy::Inactivity,
            ] {
                if other != cause {
                    assert_eq!(
                        hidden.after_policy_change(without(other)),
                        hidden,
                        "{cause:?} must survive disabling {other:?}"
                    );
                }
            }
        }
    }
}
