/// Pointer behavior driven by compositor focus actions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PointerConfig {
    follow_focus: bool,
}

impl PointerConfig {
    /// Whether successful explicit focus actions center the pointer on the focused window.
    pub fn follow_focus(self) -> bool {
        self.follow_focus
    }

    pub(crate) fn set_follow_focus(&mut self, follow: bool) {
        self.follow_focus = follow;
    }
}
