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
    unresponsive: BorderPaint,
    pinned: Option<BorderPaint>,
    above: Option<BorderPaint>,
    captured: Option<BorderPaint>,
}

/// which of a view's paints its border takes. A hung window is marked even
/// while focused, because that is the window a user is trying to close
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BorderState {
    Unresponsive,
    Captured,
    Focused,
    Urgent,
    Pinned,
    Above,
    Unfocused,
}

/// live compositor facts that can change a window's border paint
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BorderFacts {
    pub focused: bool,
    pub urgent: bool,
    pub unresponsive: bool,
    pub captured: bool,
    pub pinned: bool,
    pub above: bool,
}

impl BorderState {
    /// ranks live facts; an optional marker with no paint falls through
    pub fn resolve(facts: BorderFacts, has_paint: impl Fn(Self) -> bool) -> Self {
        if facts.unresponsive {
            Self::Unresponsive
        } else if facts.captured && has_paint(Self::Captured) {
            Self::Captured
        } else if facts.focused {
            Self::Focused
        } else if facts.urgent {
            Self::Urgent
        } else if facts.pinned && has_paint(Self::Pinned) {
            Self::Pinned
        } else if facts.above && has_paint(Self::Above) {
            Self::Above
        } else {
            Self::Unfocused
        }
    }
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

    /// border paint for a view whose client stopped answering pings
    pub fn unresponsive(self) -> BorderPaint {
        self.unresponsive
    }

    pub fn pinned(self) -> Option<BorderPaint> {
        self.pinned
    }

    pub fn above(self) -> Option<BorderPaint> {
        self.above
    }

    pub fn captured(self) -> Option<BorderPaint> {
        self.captured
    }

    pub fn paint_for(self, state: BorderState) -> Option<BorderPaint> {
        match state {
            BorderState::Unresponsive => Some(self.unresponsive),
            BorderState::Captured => self.captured,
            BorderState::Focused => Some(self.focused),
            BorderState::Urgent => Some(self.urgent),
            BorderState::Pinned => self.pinned,
            BorderState::Above => self.above,
            BorderState::Unfocused => Some(self.unfocused),
        }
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

    pub(crate) fn set_unresponsive(&mut self, paint: BorderPaint) {
        self.unresponsive = paint;
    }

    pub(crate) fn set_pinned(&mut self, paint: BorderPaint) {
        self.pinned = Some(paint);
    }

    pub(crate) fn set_above(&mut self, paint: BorderPaint) {
        self.above = Some(paint);
    }

    pub(crate) fn set_captured(&mut self, paint: BorderPaint) {
        self.captured = Some(paint);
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
            unresponsive: BorderPaint::solid(Rgba::new(0xe0, 0xaf, 0x68, 0xff)),
            pinned: None,
            above: None,
            captured: None,
        }
    }
}
