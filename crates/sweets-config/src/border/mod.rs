pub(crate) mod lua;
mod paint;
mod rule;

pub use paint::BorderPaint;
pub use rule::{BorderOverride, BorderWidthOverride};

use crate::Rgba;

/// compositor-side window border policy
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorderConfig {
    width: u16,
    smart: bool,
    focused: BorderPaint,
    unfocused: BorderPaint,
    urgent: BorderPaint,
}

impl BorderConfig {
    /// largest accepted border width in logical pixels
    pub const MAX_WIDTH: u16 = 64;

    /// border width inset from the compositor-owned outer rectangle
    pub fn width(self) -> u16 {
        self.width
    }

    /// whether the sole mapped tiled view omits its border
    pub fn smart(self) -> bool {
        self.smart
    }

    /// border paint for the focused view
    pub fn focused(self) -> BorderPaint {
        self.focused
    }

    /// border paint for an unfocused attention-requesting view
    pub fn urgent(self) -> BorderPaint {
        self.urgent
    }

    /// border paint for an ordinary unfocused view
    pub fn unfocused(self) -> BorderPaint {
        self.unfocused
    }

    pub(crate) fn set_width(&mut self, width: u16) {
        self.width = width;
    }

    pub(crate) fn set_smart(&mut self, smart: bool) {
        self.smart = smart;
    }

    pub(crate) fn set_focused(&mut self, paint: BorderPaint) {
        self.focused = paint;
    }

    pub(crate) fn set_unfocused(&mut self, paint: BorderPaint) {
        self.unfocused = paint;
    }

    pub(crate) fn set_urgent(&mut self, paint: BorderPaint) {
        self.urgent = paint;
    }
}

impl Default for BorderConfig {
    fn default() -> Self {
        Self {
            width: 2,
            smart: false,
            focused: BorderPaint::solid(Rgba::new(0xc2, 0x7a, 0xff, 0xff)),
            unfocused: BorderPaint::solid(Rgba::new(0x33, 0x33, 0x38, 0xff)),
            urgent: BorderPaint::solid(Rgba::new(0xf7, 0x76, 0x8e, 0xff)),
        }
    }
}
