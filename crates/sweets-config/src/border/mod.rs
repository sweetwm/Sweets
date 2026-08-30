pub(crate) mod lua;

use crate::Rgba;

/// Compositor-side window border policy
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorderConfig {
    width: u16,
    smart: bool,
    focused: Rgba,
    unfocused: Rgba,
    urgent: Rgba,
}

impl BorderConfig {
    /// Largest accepted border width in logical pixels
    pub const MAX_WIDTH: u16 = 64;

    /// Border width inset from the compositor-owned outer rectangle
    pub fn width(self) -> u16 {
        self.width
    }

    /// Whether the sole mapped tiled view omits its border
    pub fn smart(self) -> bool {
        self.smart
    }

    /// Border color for the focused view
    pub fn focused(self) -> Rgba {
        self.focused
    }

    /// Border color for an unfocused attention-requesting view
    pub fn urgent(self) -> Rgba {
        self.urgent
    }

    /// Border color for an ordinary unfocused view
    pub fn unfocused(self) -> Rgba {
        self.unfocused
    }

    pub(crate) fn set_width(&mut self, width: u16) {
        self.width = width;
    }

    pub(crate) fn set_smart(&mut self, smart: bool) {
        self.smart = smart;
    }

    pub(crate) fn set_focused(&mut self, color: Rgba) {
        self.focused = color;
    }

    pub(crate) fn set_unfocused(&mut self, color: Rgba) {
        self.unfocused = color;
    }

    pub(crate) fn set_urgent(&mut self, color: Rgba) {
        self.urgent = color;
    }
}

impl Default for BorderConfig {
    fn default() -> Self {
        Self {
            width: 2,
            smart: false,
            focused: Rgba::new(0xc2, 0x7a, 0xff, 0xff),
            unfocused: Rgba::new(0x33, 0x33, 0x38, 0xff),
            urgent: Rgba::new(0xf7, 0x76, 0x8e, 0xff),
        }
    }
}
