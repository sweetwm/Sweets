/// pointer resize started on a window's border, or on the gap beside it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorderResize {
    enabled: bool,
    grab: u16,
}

impl BorderResize {
    /// largest accepted outward margin, in logical pixels
    pub const GRAB_MAX: u16 = 64;

    /// margin used when only resize_on_border is written
    pub const DEFAULT_GRAB: u16 = 8;

    /// a policy with both fields given explicitly, the margin bounded
    pub fn new(enabled: bool, grab: u16) -> Self {
        Self {
            enabled,
            grab: grab.min(Self::GRAB_MAX),
        }
    }

    /// whether a bare left press on compositor-owned window space resizes
    pub fn enabled(self) -> bool {
        self.enabled
    }

    /// logical pixels the grab area reaches outside the window's outer edge
    pub fn grab(self) -> u16 {
        if self.enabled { self.grab } else { 0 }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_grab(&mut self, grab: u16) {
        self.grab = grab.min(Self::GRAB_MAX);
    }
}

impl Default for BorderResize {
    fn default() -> Self {
        Self {
            enabled: false,
            grab: Self::DEFAULT_GRAB,
        }
    }
}
