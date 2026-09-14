pub(crate) mod lua;

use crate::Edges;

/// logical-pixel spacing around and between tiled windows
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GapsConfig {
    inner: u16,
    outer: Edges,
    smart: bool,
}

impl GapsConfig {
    /// largest accepted inner gap in logical pixels
    pub const MAX: u16 = 4_096;

    /// gap inserted once between adjacent tiled slots
    pub fn inner(self) -> u16 {
        self.inner
    }

    /// per-edge margin inset from the current output work area
    pub fn outer(self) -> Edges {
        self.outer
    }

    /// whether a sole tiled window omits the outer margin
    pub fn smart(self) -> bool {
        self.smart
    }

    pub(crate) fn set_inner(&mut self, inner: u16) {
        self.inner = inner;
    }

    pub(crate) fn set_outer(&mut self, outer: Edges) {
        self.outer = outer;
    }

    pub(crate) fn set_smart(&mut self, smart: bool) {
        self.smart = smart;
    }
}

impl Default for GapsConfig {
    fn default() -> Self {
        Self {
            inner: 8,
            outer: Edges::uniform(8),
            smart: false,
        }
    }
}
