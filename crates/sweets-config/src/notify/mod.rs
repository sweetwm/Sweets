pub(crate) mod lua;

use std::sync::Arc;

use crate::Rgba;

/// output edge occupied by the configuration-error bar
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NotifyPosition {
    #[default]
    Top,
    Bottom,
}

/// appearance of the compositor-owned configuration-error bar
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NotifyConfig {
    background: Rgba,
    text: Rgba,
    accent: Rgba,
    font: Arc<str>,
    position: NotifyPosition,
}

impl NotifyConfig {
    /// error-bar background color.
    pub fn background(&self) -> Rgba {
        self.background
    }

    /// error-bar title, message, and hint color.
    pub fn text(&self) -> Rgba {
        self.text
    }

    /// error-bar leading stripe color.
    pub fn accent(&self) -> Rgba {
        self.accent
    }

    /// pango font description used for the message and derived title.
    pub fn font(&self) -> &str {
        &self.font
    }

    /// output edge used by the error bar
    pub fn position(&self) -> NotifyPosition {
        self.position
    }

    pub(crate) fn set_position(&mut self, position: NotifyPosition) {
        self.position = position;
    }

    pub(crate) fn set_background(&mut self, color: Rgba) {
        self.background = color;
    }

    pub(crate) fn set_text(&mut self, color: Rgba) {
        self.text = color;
    }

    pub(crate) fn set_accent(&mut self, color: Rgba) {
        self.accent = color;
    }

    pub(crate) fn set_font(&mut self, font: String) {
        self.font = font.into();
    }
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            background: Rgba::new(0x6b, 0x12, 0x12, 0xff),
            text: Rgba::new(0xff, 0xff, 0xff, 0xff),
            accent: Rgba::new(0xed, 0x45, 0x45, 0xff),
            font: Arc::from("Monospace 10"),
            position: NotifyPosition::default(),
        }
    }
}
