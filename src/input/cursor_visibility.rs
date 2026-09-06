use super::InputOrigin;

/// Why the cursor is currently hidden from the display
///
/// A hide records its own cause so that a reload disabling one policy cannot
/// reveal a cursor the other policy is still hiding
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CursorHiddenBy {
    /// An accepted automatic follow moved the pointer
    Follow,
    /// A physical key press was observed
    KeyPress,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum CursorVisibility {
    #[default]
    Visible,
    Hidden(CursorHiddenBy),
}

impl CursorVisibility {
    pub(super) fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden(_))
    }

    /// Stable diagnostic spelling naming which policy owns the current state
    pub(super) fn log_name(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden(CursorHiddenBy::Follow) => "hidden_after_follow",
            Self::Hidden(CursorHiddenBy::KeyPress) => "hidden_after_key_press",
        }
    }

    pub(super) fn after_follow(self, hide_when_following: bool) -> Self {
        if hide_when_following {
            Self::Hidden(CursorHiddenBy::Follow)
        } else {
            // A follow that does not hide still ends its own hide, but must
            // leave a key-press hide alone: the key press that requested the
            // follow is exactly what asked for it
            self.revealed_from(CursorHiddenBy::Follow)
        }
    }

    pub(super) fn after_key_press(self, hide_on_key_press: bool) -> Self {
        if hide_on_key_press {
            Self::Hidden(CursorHiddenBy::KeyPress)
        } else {
            // Typing never reveals. Only physical pointer input does
            self
        }
    }

    pub(super) fn after_pointer_activity(self, origin: InputOrigin) -> Self {
        if origin == InputOrigin::Physical {
            Self::Visible
        } else {
            self
        }
    }

    pub(super) fn after_policy_change(
        self,
        hide_when_following: bool,
        hide_on_key_press: bool,
    ) -> Self {
        match self {
            Self::Hidden(CursorHiddenBy::Follow) if !hide_when_following => Self::Visible,
            Self::Hidden(CursorHiddenBy::KeyPress) if !hide_on_key_press => Self::Visible,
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
    use super::{CursorHiddenBy, CursorVisibility, InputOrigin};

    const FOLLOW: CursorVisibility = CursorVisibility::Hidden(CursorHiddenBy::Follow);
    const KEY_PRESS: CursorVisibility = CursorVisibility::Hidden(CursorHiddenBy::KeyPress);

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
    fn disabled_key_press_hiding_never_reveals() {
        assert_eq!(FOLLOW.after_key_press(false), FOLLOW);
        assert_eq!(
            CursorVisibility::Visible.after_key_press(false),
            CursorVisibility::Visible
        );
    }

    #[test]
    fn follow_without_hiding_retains_a_key_press_hide() {
        assert_eq!(KEY_PRESS.after_follow(false), KEY_PRESS);
        assert_eq!(FOLLOW.after_follow(false), CursorVisibility::Visible);
    }

    #[test]
    fn disabling_one_policy_reveals_only_its_own_hide() {
        assert_eq!(
            FOLLOW.after_policy_change(false, true),
            CursorVisibility::Visible
        );
        assert_eq!(FOLLOW.after_policy_change(true, false), FOLLOW);
        assert_eq!(
            KEY_PRESS.after_policy_change(true, false),
            CursorVisibility::Visible
        );
        assert_eq!(KEY_PRESS.after_policy_change(false, true), KEY_PRESS);
        assert_eq!(
            CursorVisibility::Visible.after_policy_change(true, true),
            CursorVisibility::Visible
        );
    }
}
