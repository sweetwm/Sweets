pub(crate) mod lua;

/// placement used when pointer focus following selects a managed window
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FollowFocusBehavior {
    #[default]
    Center,
    Remember,
}

/// pointer following policy for focus, workspace and window lifecycle changes
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerConfig {
    focus_follows_mouse: bool,
    focus_follows_mouse_threshold: u16,
    focus_under_pointer_on_close: bool,
    swallow_focus_click: bool,
    follow_focus: bool,
    follow_focus_behavior: FollowFocusBehavior,
    follow_workspace: bool,
    follow_new_window: bool,
    follow_new_window_dialogs: bool,
    hide_when_following: bool,
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            focus_follows_mouse: true,
            focus_follows_mouse_threshold: 0,
            focus_under_pointer_on_close: false,
            swallow_focus_click: false,
            follow_focus: false,
            follow_focus_behavior: FollowFocusBehavior::Center,
            follow_workspace: false,
            follow_new_window: false,
            follow_new_window_dialogs: true,
            hide_when_following: false,
        }
    }
}

impl PointerConfig {
    /// moving the pointer into a managed window focuses it
    pub fn focus_follows_mouse(self) -> bool {
        self.focus_follows_mouse
    }

    /// logical pixels the pointer must move within a newly entered window before focus follows
    pub fn focus_follows_mouse_threshold(self) -> u16 {
        self.focus_follows_mouse_threshold
    }

    /// prefer the window under the pointer when the focused window closes
    pub fn focus_under_pointer_on_close(self) -> bool {
        self.focus_under_pointer_on_close
    }

    /// consume an ordinary click that changes keyboard focus, including its release
    pub fn swallow_focus_click(self) -> bool {
        self.swallow_focus_click
    }

    /// successful explicit focus actions move the pointer onto the focused window
    pub fn follow_focus(self) -> bool {
        self.follow_focus
    }

    /// placement used by successful explicit focus actions
    pub fn follow_focus_behavior(self) -> FollowFocusBehavior {
        self.follow_focus_behavior
    }

    /// successful explicit workspace changes move the pointer to the destination
    pub fn follow_workspace(self) -> bool {
        self.follow_workspace
    }

    /// newly focused managed toplevels receive the pointer after their first map
    pub fn follow_new_window(self) -> bool {
        self.follow_new_window
    }

    /// new window following also applies to managed dialogs and transients
    pub fn follow_new_window_dialogs(self) -> bool {
        self.follow_new_window_dialogs
    }

    /// automatic pointer following hides the cursor until physical pointer input
    pub fn hide_when_following(self) -> bool {
        self.hide_when_following
    }

    pub(crate) fn set_focus_follows_mouse(&mut self, follow: bool) {
        self.focus_follows_mouse = follow;
    }

    pub(crate) fn set_focus_follows_mouse_threshold(&mut self, threshold: u16) {
        self.focus_follows_mouse_threshold = threshold;
    }

    pub(crate) fn set_focus_under_pointer_on_close(&mut self, enabled: bool) {
        self.focus_under_pointer_on_close = enabled;
    }

    pub(crate) fn set_swallow_focus_click(&mut self, swallow: bool) {
        self.swallow_focus_click = swallow;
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

    pub(crate) fn set_follow_workspace(&mut self, follow: bool) {
        self.follow_workspace = follow;
    }

    pub(crate) fn set_follow_new_window(&mut self, follow: bool) {
        self.follow_new_window = follow;
    }

    pub(crate) fn set_follow_new_window_dialogs(&mut self, follow: bool) {
        self.follow_new_window_dialogs = follow;
    }

    pub(crate) fn set_hide_when_following(&mut self, hide: bool) {
        self.hide_when_following = hide;
    }
}
