use super::InputOrigin;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum CursorVisibility {
    #[default]
    Visible,
    HiddenAfterFollow,
}

impl CursorVisibility {
    pub(super) fn is_hidden_after_follow(self) -> bool {
        self == Self::HiddenAfterFollow
    }

    pub(super) fn after_follow(self, hide_when_following: bool) -> Self {
        if hide_when_following {
            Self::HiddenAfterFollow
        } else {
            Self::Visible
        }
    }

    pub(super) fn after_pointer_activity(self, origin: InputOrigin) -> Self {
        if origin == InputOrigin::Physical {
            Self::Visible
        } else {
            self
        }
    }

    pub(super) fn after_policy_change(self, hide_when_following: bool) -> Self {
        if hide_when_following {
            self
        } else {
            Self::Visible
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CursorVisibility, InputOrigin};

    #[test]
    fn follow_hiding_survives_virtual_input_until_physical_pointer_activity() {
        let hidden = CursorVisibility::Visible.after_follow(true);
        assert!(hidden.is_hidden_after_follow());
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualPointer)
                .is_hidden_after_follow()
        );
        assert!(
            hidden
                .after_pointer_activity(InputOrigin::VirtualKeyboard)
                .is_hidden_after_follow()
        );
        assert_eq!(
            hidden.after_pointer_activity(InputOrigin::Physical),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn disabling_policy_reveals_without_hiding_when_enabled() {
        let hidden = CursorVisibility::Visible.after_follow(true);
        assert_eq!(hidden.after_policy_change(false), CursorVisibility::Visible);
        assert_eq!(
            CursorVisibility::Visible.after_policy_change(true),
            CursorVisibility::Visible
        );
        assert_eq!(
            CursorVisibility::HiddenAfterFollow.after_follow(false),
            CursorVisibility::Visible
        );
    }
}
