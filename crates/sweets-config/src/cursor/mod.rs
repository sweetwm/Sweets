pub(crate) mod lua;

/// Compositor-owned XCursor theme and logical size
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CursorConfig {
    theme: Option<String>,
    size: u16,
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

    pub(crate) fn set_theme(&mut self, theme: String) {
        self.theme = Some(theme);
    }

    pub(crate) fn set_size(&mut self, size: u16) {
        self.size = size;
    }
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            theme: None,
            size: 24,
        }
    }
}
