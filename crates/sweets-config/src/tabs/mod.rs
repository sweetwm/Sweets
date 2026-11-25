pub(crate) mod lua;

use crate::{BorderConfig, BorderPaint, Rgba};
use std::sync::Arc;

/// runtime visibility choice for the focused group's tab bar
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabBarAction {
    Show,
    Hide,
    Toggle,
    Reset,
}

/// opening policy and settings for the compositor-owned tab bar
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TabsConfig {
    pub(crate) new_window: TabNewWindow,
    pub(crate) new_tab_position: NewTabPosition,
    pub(crate) middle_click_close: bool,
    pub(crate) scroll_to_switch: bool,
    pub(crate) font: Arc<str>,
    pub(crate) text: [Rgba; 4],
    pub(crate) align: TabAlign,
    pub(crate) titles: bool,
    pub(crate) icons: bool,
    pub(crate) position: TabBarPosition,
    pub(crate) height: u16,
    pub(crate) gap: u16,
    pub(crate) spacing: u16,
    pub(crate) corner_radius: u16,
    pub(crate) border_width: u16,
    pub(crate) border_color: BorderPaint,
    pub(crate) hide_when_single: bool,
    pub(crate) focused: BorderPaint,
    pub(crate) active: BorderPaint,
    pub(crate) inactive: BorderPaint,
    pub(crate) urgent: BorderPaint,
    pub(crate) locked: Option<Arc<LockedTabPaints>>,
}

#[derive(Debug, Default, Eq, PartialEq, Clone)]
pub(crate) struct LockedTabPaints {
    focused: Option<BorderPaint>,
    active: Option<BorderPaint>,
    inactive: Option<BorderPaint>,
}

/// vertical edge reserved for the tab bar
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabBarPosition {
    #[default]
    Top,
    Bottom,
}

/// Horizontal placement of tab labels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
}

/// Opening fallback for an ordinary tiled window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TabNewWindow {
    #[default]
    Tile,
    Group,
}

/// where a new window joins an existing tab group on opening
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NewTabPosition {
    #[default]
    Next,
    End,
}

impl TabsConfig {
    /// Whether a new tiled window may join the destination's focused group.
    pub fn new_window(&self) -> TabNewWindow {
        self.new_window
    }

    pub fn new_tab_position(&self) -> NewTabPosition {
        self.new_tab_position
    }

    /// update only the settings for future openings
    pub fn replace_opening_policy(&mut self, config: &Self) {
        self.new_window = config.new_window;
        self.new_tab_position = config.new_tab_position;
    }

    pub fn middle_click_close(&self) -> bool {
        self.middle_click_close
    }

    /// wheel detents over a tab select another member
    pub fn scroll_to_switch(&self) -> bool {
        self.scroll_to_switch
    }

    pub fn font(&self) -> &str {
        &self.font
    }
    /// text colors in focused, active, inactive and urgent order
    pub fn text(&self) -> [Rgba; 4] {
        self.text
    }
    pub fn align(&self) -> TabAlign {
        self.align
    }
    pub fn titles(&self) -> bool {
        self.titles
    }
    pub fn icons(&self) -> bool {
        self.icons
    }

    /// edge of the group slot occupied by the tab bar
    pub fn position(&self) -> TabBarPosition {
        self.position
    }

    /// Indicator height in logical pixels.
    pub fn height(&self) -> u16 {
        self.height
    }
    /// Space between indicator and window in logical pixels.
    pub fn gap(&self) -> u16 {
        self.gap
    }
    /// space between adjacent tab segments in logical pixels
    pub fn spacing(&self) -> u16 {
        self.spacing
    }
    /// indicator corner radius in logical pixels
    pub fn corner_radius(&self) -> u16 {
        self.corner_radius
    }
    /// outline width inside each tab, in logical pixels, zero disables it
    pub fn border_width(&self) -> u16 {
        self.border_width
    }
    /// outline paint shared by every tab state
    pub fn border_color(&self) -> BorderPaint {
        self.border_color
    }
    /// hide the indicator and its reservation for one participating tab
    pub fn hide_when_single(&self) -> bool {
        self.hide_when_single
    }
    /// Paint of the shown tab in the focused group.
    pub fn focused(&self, locked: bool) -> BorderPaint {
        self.locked_paints(locked)
            .and_then(|paints| paints.focused)
            .unwrap_or(self.focused)
    }
    /// Paint of the shown tab in an unfocused group.
    pub fn active(&self, locked: bool) -> BorderPaint {
        self.locked_paints(locked)
            .and_then(|paints| paints.active)
            .unwrap_or(self.active)
    }
    /// Paint of a hidden tab.
    pub fn inactive(&self, locked: bool) -> BorderPaint {
        self.locked_paints(locked)
            .and_then(|paints| paints.inactive)
            .unwrap_or(self.inactive)
    }
    /// Paint of a tab requesting attention.
    pub fn urgent(&self) -> BorderPaint {
        self.urgent
    }

    fn locked_paints(&self, locked: bool) -> Option<&LockedTabPaints> {
        self.locked.as_deref().filter(|_| locked)
    }
}

impl Default for TabsConfig {
    fn default() -> Self {
        let border = BorderConfig::default();
        Self {
            new_window: TabNewWindow::Tile,
            new_tab_position: NewTabPosition::default(),
            middle_click_close: true,
            scroll_to_switch: true,
            font: Arc::from("Sans 10"),
            text: [Rgba::new(255, 255, 255, 255); 4],
            align: TabAlign::Left,
            titles: true,
            icons: true,
            position: TabBarPosition::default(),
            height: 24,
            gap: 4,
            spacing: 0,
            corner_radius: 4,
            border_width: 0,
            border_color: border.unfocused(),
            hide_when_single: false,
            focused: border.focused(),
            active: border.unfocused(),
            inactive: BorderPaint::solid(crate::Rgba::new(40, 40, 40, 255)),
            urgent: border.urgent(),
            locked: None,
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
