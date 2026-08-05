/// Placement used when pointer focus-following selects a managed window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FollowFocusBehavior {
    /// Place the pointer at the center of the presented window.
    #[default]
    Center,
    /// Restore the last physical pointer position recorded within the window.
    Remember,
}

/// Pointer behavior driven by compositor focus actions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PointerConfig {
    follow_focus: bool,
    follow_focus_behavior: FollowFocusBehavior,
}

impl PointerConfig {
    /// Whether successful explicit focus actions move the pointer onto the focused window.
    pub fn follow_focus(self) -> bool {
        self.follow_focus
    }

    /// Placement used by successful explicit focus actions.
    pub fn follow_focus_behavior(self) -> FollowFocusBehavior {
        self.follow_focus_behavior
    }

    pub(crate) fn set_follow_focus(&mut self, follow: bool) {
        self.follow_focus = follow;
    }

    pub(crate) fn set_follow_focus_restore(&mut self, restore: bool) {
        self.follow_focus_behavior = if restore {
            FollowFocusBehavior::Remember
        } else {
            FollowFocusBehavior::Center
        };
    }
}
