pub(crate) mod lua;

/// Compositor-owned XCursor theme, logical size, and visibility policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CursorConfig {
    theme: Option<String>,
    size: u16,
    hide_on_key_press: bool,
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

    pub(crate) fn set_theme(&mut self, theme: String) {
        self.theme = Some(theme);
    }

    pub(crate) fn set_size(&mut self, size: u16) {
        self.size = size;
    }

    pub(crate) fn set_hide_on_key_press(&mut self, hide: bool) {
        self.hide_on_key_press = hide;
    }
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            theme: None,
            size: 24,
            hide_on_key_press: false,
        }
    }
}
