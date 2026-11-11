//! held-modifier recent-windows switcher

pub(crate) mod lua;

use std::{sync::Arc, time::Duration};

use crate::Rgba;

pub(crate) const DEBOUNCE_MAX_MILLIS: i32 = 10_000;
pub(crate) const OPEN_DELAY_MAX_MILLIS: i32 = 5_000;
pub(crate) const MAX_WINDOWS_LIMIT: i32 = 64;
pub(crate) const ICON_SIZE_MAX: i32 = 128;
pub(crate) const CORNER_RADIUS_MAX: i32 = 64;

const DEFAULT_FONT: &str = "Sans 11";

/// presentation of the same recent-window order
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecentWindowsStyle {
    /// vertical rows of icons and window titles
    #[default]
    List,
    /// horizontal icon tiles with the selected window's caption below
    Icons,
}

/// the switcher's behavior and appearance
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecentWindowsConfig {
    style: RecentWindowsStyle,
    enabled: bool,
    previews: bool,
    debounce: u16,
    open_delay: u16,
    max_windows: u8,
    background: Rgba,
    text: Rgba,
    secondary: Rgba,
    selection: Rgba,
    font: Arc<str>,
    icon_size: i32,
    corner_radius: u8,
    selection_corner_radius: u8,
}

impl Default for RecentWindowsConfig {
    fn default() -> Self {
        Self {
            style: RecentWindowsStyle::default(),
            enabled: true,
            previews: false,
            debounce: 750,
            open_delay: 150,
            max_windows: 12,
            background: Rgba::new(0x1c, 0x1e, 0x24, 0xf2),
            text: Rgba::new(0xe6, 0xe9, 0xf0, 0xff),
            secondary: Rgba::new(0x98, 0x9f, 0xb0, 0xff),
            selection: Rgba::new(0x4c, 0x7d, 0xff, 0xff),
            font: Arc::from(DEFAULT_FONT),
            icon_size: 32,
            corner_radius: 0,
            selection_corner_radius: 0,
        }
    }
}

impl RecentWindowsConfig {
    pub fn style(&self) -> RecentWindowsStyle {
        self.style
    }

    pub(crate) fn set_style(&mut self, style: RecentWindowsStyle) {
        self.style = style;
    }

    /// whether the switcher actions do anything at all
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// show the selected window's content beside the switcher rows
    pub fn previews(&self) -> bool {
        self.previews
    }

    pub(crate) fn set_previews(&mut self, previews: bool) {
        self.previews = previews;
    }

    /// how long a focus must be held before it counts as recently used. A
    /// window crossed on the way to the target is skipped by this, and input to
    /// the window overrides it
    pub fn debounce(&self) -> Duration {
        Duration::from_millis(u64::from(self.debounce))
    }

    /// how long the overlay is held back, so a quick tap commits without ever
    /// drawing it
    pub fn open_delay(&self) -> Duration {
        Duration::from_millis(u64::from(self.open_delay))
    }

    /// most windows the switcher lists
    pub fn max_windows(&self) -> usize {
        usize::from(self.max_windows)
    }

    pub fn background(&self) -> Rgba {
        self.background
    }

    pub fn text(&self) -> Rgba {
        self.text
    }

    /// color of the application identity beneath each title
    pub fn secondary(&self) -> Rgba {
        self.secondary
    }

    /// color of the row or tile highlight marking the selected window
    pub fn selection(&self) -> Rgba {
        self.selection
    }

    /// pango font description used for the switcher text
    pub fn font(&self) -> &str {
        &self.font
    }

    /// logical edge of each window's icon; zero draws no icons
    pub fn icon_size(&self) -> i32 {
        self.icon_size
    }

    /// outer panel radius in logical pixels; zero keeps square corners
    pub fn corner_radius(&self) -> i32 {
        i32::from(self.corner_radius)
    }

    /// selected row or tile radius in logical pixels, independent of the panel
    pub fn selection_corner_radius(&self) -> i32 {
        i32::from(self.selection_corner_radius)
    }

    pub(crate) fn set_corner_radius(&mut self, radius: u8) {
        self.corner_radius = radius;
    }

    pub(crate) fn set_selection_corner_radius(&mut self, radius: u8) {
        self.selection_corner_radius = radius;
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_debounce(&mut self, millis: u16) {
        self.debounce = millis;
    }

    pub(crate) fn set_open_delay(&mut self, millis: u16) {
        self.open_delay = millis;
    }

    pub(crate) fn set_max_windows(&mut self, windows: u8) {
        self.max_windows = windows;
    }

    pub(crate) fn set_background(&mut self, color: Rgba) {
        self.background = color;
    }

    pub(crate) fn set_text(&mut self, color: Rgba) {
        self.text = color;
    }

    pub(crate) fn set_secondary(&mut self, color: Rgba) {
        self.secondary = color;
    }

    pub(crate) fn set_selection(&mut self, color: Rgba) {
        self.selection = color;
    }

    pub(crate) fn set_font(&mut self, font: String) {
        self.font = font.into();
    }

    pub(crate) fn set_icon_size(&mut self, size: i32) {
        self.icon_size = size;
    }
}
