pub(crate) mod lua;

use std::sync::Arc;

use crate::Rgba;

/// Largest distance the indicator may be pushed away from its output edge
pub(crate) const MARGIN_MAX: i32 = 512;

/// Where the compositor-owned mode indicator sits on each enabled output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ModeIndicatorPosition {
    TopLeft,
    #[default]
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl ModeIndicatorPosition {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let position = if name.eq_ignore_ascii_case("top_left") {
            Self::TopLeft
        } else if name.eq_ignore_ascii_case("top_center") {
            Self::TopCenter
        } else if name.eq_ignore_ascii_case("top_right") {
            Self::TopRight
        } else if name.eq_ignore_ascii_case("bottom_left") {
            Self::BottomLeft
        } else if name.eq_ignore_ascii_case("bottom_center") {
            Self::BottomCenter
        } else if name.eq_ignore_ascii_case("bottom_right") {
            Self::BottomRight
        } else {
            return None;
        };
        Some(position)
    }

    /// Whether the config-error bar, which owns the top edge of every output,
    /// can cover this position
    pub fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopCenter | Self::TopRight)
    }

    /// Fraction of the free horizontal space placed before the indicator
    pub fn horizontal_bias(self) -> f64 {
        match self {
            Self::TopLeft | Self::BottomLeft => 0.0,
            Self::TopCenter | Self::BottomCenter => 0.5,
            Self::TopRight | Self::BottomRight => 1.0,
        }
    }
}

/// Appearance of the compositor-owned binding-mode indicator
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModeIndicatorConfig {
    enabled: bool,
    background: Rgba,
    text: Rgba,
    accent: Rgba,
    font: Arc<str>,
    position: ModeIndicatorPosition,
    margin: i32,
}

impl ModeIndicatorConfig {
    /// Whether an active mode is announced on screen at all
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn background(&self) -> Rgba {
        self.background
    }

    pub fn text(&self) -> Rgba {
        self.text
    }

    /// Leading stripe and mode-name color
    pub fn accent(&self) -> Rgba {
        self.accent
    }

    /// Pango font description used for the indicator text
    pub fn font(&self) -> &str {
        &self.font
    }

    pub fn position(&self) -> ModeIndicatorPosition {
        self.position
    }

    /// Logical distance kept between the indicator and its output edge
    pub fn margin(&self) -> i32 {
        self.margin
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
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

    pub(crate) fn set_position(&mut self, position: ModeIndicatorPosition) {
        self.position = position;
    }

    pub(crate) fn set_margin(&mut self, margin: i32) {
        self.margin = margin;
    }
}

impl Default for ModeIndicatorConfig {
    fn default() -> Self {
        Self {
            // A mode with no on-screen indicator is the trap this feature is
            // most often reported as, so it is announced unless asked not to be
            enabled: true,
            background: Rgba::new(0x1c, 0x1f, 0x26, 0xe6),
            text: Rgba::new(0xff, 0xff, 0xff, 0xff),
            accent: Rgba::new(0x7a, 0xa2, 0xf7, 0xff),
            font: Arc::from("Monospace 10"),
            position: ModeIndicatorPosition::TopCenter,
            margin: 12,
        }
    }
}
