pub(crate) mod lua;

use std::sync::Arc;

use crate::Rgba;

/// most columns the bindings overlay may split its list into
pub(crate) const COLUMNS_MAX: i32 = 4;

/// appearance of the compositor-owned overlay listing the active bindings
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindingsOverlayConfig {
    columns: u8,
    background: Rgba,
    text: Rgba,
    category_color: Rgba,
    accent: Rgba,
    font: Arc<str>,
}

impl BindingsOverlayConfig {
    /// how many columns the list is split into, at least one
    pub fn columns(&self) -> u8 {
        self.columns
    }

    pub fn background(&self) -> Rgba {
        self.background
    }

    pub fn text(&self) -> Rgba {
        self.text
    }

    pub fn category_color(&self) -> Rgba {
        self.category_color
    }

    pub fn accent(&self) -> Rgba {
        self.accent
    }

    pub fn font(&self) -> &str {
        &self.font
    }

    pub(crate) fn set_columns(&mut self, columns: u8) {
        self.columns = columns;
    }

    pub(crate) fn set_background(&mut self, color: Rgba) {
        self.background = color;
    }

    pub(crate) fn set_text(&mut self, color: Rgba) {
        self.text = color;
    }

    pub(crate) fn set_category_color(&mut self, color: Rgba) {
        self.category_color = color;
    }

    pub(crate) fn set_accent(&mut self, color: Rgba) {
        self.accent = color;
    }

    pub(crate) fn set_font(&mut self, font: String) {
        self.font = font.into();
    }
}

impl Default for BindingsOverlayConfig {
    fn default() -> Self {
        Self {
            columns: 2,
            background: Rgba::new(0x1c, 0x1f, 0x26, 0xf2),
            text: Rgba::new(0xe6, 0xe9, 0xf0, 0xff),
            category_color: Rgba::new(0xe6, 0xe9, 0xf0, 0xff),
            accent: Rgba::new(0x7a, 0xa2, 0xf7, 0xff),
            font: Arc::from("Monospace 10"),
        }
    }
}
