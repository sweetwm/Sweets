pub(crate) mod lua;

/// Logical-pixel spacing around and between tiled windows
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GapsConfig {
    inner: u16,
    outer: u16,
    smart: bool,
}

impl GapsConfig {
    /// Largest accepted inner or outer gap in logical pixels
    pub const MAX: u16 = 4_096;

    /// Gap inserted once between adjacent tiled slots
    pub fn inner(self) -> u16 {
        self.inner
    }

    /// Margin inset from the current output work area
    pub fn outer(self) -> u16 {
        self.outer
    }

    /// Whether a sole tiled window omits the outer margin
    pub fn smart(self) -> bool {
        self.smart
    }

    pub(crate) fn set_inner(&mut self, inner: u16) {
        self.inner = inner;
    }

    pub(crate) fn set_outer(&mut self, outer: u16) {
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
            outer: 8,
            smart: false,
        }
    }
}
