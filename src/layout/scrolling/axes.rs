//! a strip's axes on the screen

use sweets_config::StripDirection;

use crate::layout::LayoutRect;

/// maps screen coordinates into strip order and back
///
/// Along the strip a coordinate grows from the first column toward the last,
/// so a reversed strip negates the screen axis. Across it, it is the screen
/// axis unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StripAxes(StripDirection);

impl StripAxes {
    pub(crate) const fn new(direction: StripDirection) -> Self {
        Self(direction)
    }

    pub(crate) const fn horizontal(self) -> bool {
        self.0.horizontal()
    }

    pub(crate) const fn reversed(self) -> bool {
        self.0.reversed()
    }

    pub(crate) fn along_size(self, size: (i32, i32)) -> i32 {
        if self.horizontal() { size.0 } else { size.1 }
    }

    pub(crate) fn across_size(self, size: (i32, i32)) -> i32 {
        if self.horizontal() { size.1 } else { size.0 }
    }

    /// a rectangle's screen extent on the scroll axis, low to high
    pub(crate) fn screen_span(self, rect: LayoutRect) -> (i32, i32) {
        let (location, size) = if self.horizontal() {
            (rect.location.0, rect.size.0)
        } else {
            (rect.location.1, rect.size.1)
        };
        (location, location.saturating_add(size))
    }

    /// a rectangle's screen extent across the scroll axis, low to high
    pub(crate) fn across_screen_span(self, rect: LayoutRect) -> (i32, i32) {
        let (location, size) = if self.horizontal() {
            (rect.location.1, rect.size.1)
        } else {
            (rect.location.0, rect.size.0)
        };
        (location, location.saturating_add(size))
    }

    /// a rectangle's extent along the strip, in strip order
    pub(crate) fn along_span(self, rect: LayoutRect) -> (i32, i32) {
        let (low, high) = self.screen_span(rect);
        if self.reversed() {
            (high.saturating_neg(), low.saturating_neg())
        } else {
            (low, high)
        }
    }

    /// a screen point in strip order: along the strip, then across it
    pub(crate) fn point(self, point: (f64, f64)) -> (f64, f64) {
        let (along, across) = if self.horizontal() {
            point
        } else {
            (point.1, point.0)
        };
        (if self.reversed() { -along } else { along }, across)
    }

    /// a screen delta in strip order: along the strip, then across it
    pub(crate) fn delta(self, delta: (i32, i32)) -> (i32, i32) {
        let (along, across) = if self.horizontal() {
            delta
        } else {
            (delta.1, delta.0)
        };
        (
            if self.reversed() {
                along.saturating_neg()
            } else {
                along
            },
            across,
        )
    }
}
