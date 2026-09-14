pub(crate) mod lua;

/// edge snapping applied to a floating window's pointer grab
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapConfig {
    enabled: bool,
    monitor_gap: u16,
    window_gap: u16,
    respect_gaps: bool,
}

impl SnapConfig {
    /// largest accepted capture distance, in logical pixels
    pub const GAP_MAX: u16 = 256;

    /// a policy with every field given explicitly, each bounded to its
    /// accepted range
    pub fn new(enabled: bool, monitor_gap: u16, window_gap: u16, respect_gaps: bool) -> Self {
        Self {
            enabled,
            monitor_gap: monitor_gap.min(Self::GAP_MAX),
            window_gap: window_gap.min(Self::GAP_MAX),
            respect_gaps,
        }
    }

    /// whether a floating pointer grab snaps at all
    pub fn enabled(self) -> bool {
        self.enabled
    }

    /// distance within which an edge captures the work-area boundary
    pub fn monitor_gap(self) -> u16 {
        self.monitor_gap
    }

    /// distance within which an edge captures another floating window
    pub fn window_gap(self) -> u16 {
        self.window_gap
    }

    /// whether a captured edge lands a configured gap away instead of flush
    pub fn respect_gaps(self) -> bool {
        self.respect_gaps
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_monitor_gap(&mut self, gap: u16) {
        self.monitor_gap = gap;
    }

    pub(crate) fn set_window_gap(&mut self, gap: u16) {
        self.window_gap = gap;
    }

    pub(crate) fn set_respect_gaps(&mut self, respect: bool) {
        self.respect_gaps = respect;
    }
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            monitor_gap: 10,
            window_gap: 10,
            respect_gaps: false,
        }
    }
}
