pub(crate) mod lua;

use std::time::Duration;

/// Compositor-owned XCursor theme, logical size, and visibility policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CursorConfig {
    theme: Option<String>,
    size: u16,
    hide_on_key_press: bool,
    /// Seconds of pointer inactivity before hiding. `0` disables the policy
    inactive_timeout: u16,
}

impl CursorConfig {
    /// Installed XCursor theme name
    pub fn theme(&self) -> Option<&str> {
        self.theme.as_deref()
    }

    /// Cursor size in logical pixels
    pub fn size(&self) -> u16 {
        self.size
    }

    /// Whether a physical key press hides the cursor until genuine physical pointer input
    pub fn hide_on_key_press(&self) -> bool {
        self.hide_on_key_press
    }

    pub fn inactive_timeout(&self) -> Option<Duration> {
        (self.inactive_timeout > 0).then(|| Duration::from_secs(u64::from(self.inactive_timeout)))
    }

    pub(crate) fn set_theme(&mut self, theme: String) {
        self.theme = Some(theme);
    }

    pub(crate) fn set_size(&mut self, size: u16) {
        self.size = size;
    }

    pub(crate) fn set_hide_on_key_press(&mut self, hide: bool) {
        self.hide_on_key_press = hide;
    }

    pub(crate) fn set_inactive_timeout(&mut self, seconds: u16) {
        self.inactive_timeout = seconds;
    }
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            theme: None,
            size: 24,
            hide_on_key_press: false,
            inactive_timeout: 0,
        }
    }
}
