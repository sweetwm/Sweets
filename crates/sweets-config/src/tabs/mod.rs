pub(crate) mod lua;

use crate::{BorderConfig, BorderPaint};

/// Geometry and paints of the compositor-owned tab indicator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TabsConfig {
    pub(crate) height: u16,
    pub(crate) gap: u16,
    pub(crate) corner_radius: u16,
    pub(crate) hide_when_single: bool,
    pub(crate) focused: BorderPaint,
    pub(crate) active: BorderPaint,
    pub(crate) inactive: BorderPaint,
    pub(crate) urgent: BorderPaint,
}

impl TabsConfig {
    /// Indicator height in logical pixels.
    pub fn height(self) -> u16 {
        self.height
    }
    /// Space between indicator and window in logical pixels.
    pub fn gap(self) -> u16 {
        self.gap
    }
    /// Indicator corner radius in logical pixels.
    pub fn corner_radius(self) -> u16 {
        self.corner_radius
    }
    /// Hide the indicator and its reservation for one participating tab.
    pub fn hide_when_single(self) -> bool {
        self.hide_when_single
    }
    /// Paint of the shown tab in the focused group.
    pub fn focused(self) -> BorderPaint {
        self.focused
    }
    /// Paint of the shown tab in an unfocused group.
    pub fn active(self) -> BorderPaint {
        self.active
    }
    /// Paint of a hidden tab.
    pub fn inactive(self) -> BorderPaint {
        self.inactive
    }
    /// Paint of a tab requesting attention.
    pub fn urgent(self) -> BorderPaint {
        self.urgent
    }
}

impl Default for TabsConfig {
    fn default() -> Self {
        let border = BorderConfig::default();
        Self {
            height: 24,
            gap: 4,
            corner_radius: 4,
            hide_when_single: false,
            focused: border.focused(),
            active: border.unfocused(),
            inactive: BorderPaint::solid(crate::Rgba::new(40, 40, 40, 255)),
            urgent: border.urgent(),
        }
    }
}

/// Selects a participating tab by cycle direction or one-based index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabSelection {
    /// Wrap around the participating tabs.
    Cycle(crate::CycleDirection),
    /// One-based position in the participating run.
    Index(u16),
}
