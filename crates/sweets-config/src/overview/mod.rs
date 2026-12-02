//! Workspace grid appearance and density.

pub(crate) mod lua;

use crate::Rgba;

const DEFAULT_TILE_COLOR: Rgba = Rgba::new(0x12, 0x12, 0x1c, 0xff);

/// arrangement of workspace previews
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OverviewStyle {
    #[default]
    Grid,
    Scrolling,
}

impl OverviewStyle {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Scrolling => "scrolling",
        }
    }
}

/// empty workspaces shown in the grid
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OverviewEmpty {
    /// Include empty numbered workspaces.
    #[default]
    Show,
    /// Omit empty workspaces except the selected one.
    Hide,
    /// Include one eligible empty workspace per output, preferring the selected one.
    One,
}

/// background drawn inside each workspace tile
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverviewTile {
    /// solid configured color
    Color(Rgba),
    /// output's background and bottom layers
    Wallpaper,
}

/// Appearance of the live workspace overview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewConfig {
    pub(crate) style: OverviewStyle,
    pub(crate) columns: u8,
    pub(crate) gap: u16,
    pub(crate) max_scale: f64,
    pub(crate) empty: OverviewEmpty,
    pub(crate) backdrop: Rgba,
    pub(crate) tile: OverviewTile,
    pub(crate) numbers: bool,
    pub(crate) hint_keys: [u8; 26],
    pub(crate) shadow: bool,
    pub(crate) corner_radius: u8,
    pub(crate) selected: Rgba,
    pub(crate) selected_width: u8,
}

impl Default for OverviewConfig {
    fn default() -> Self {
        Self {
            style: OverviewStyle::Grid,
            columns: 0,
            gap: 32,
            max_scale: 0.5,
            empty: OverviewEmpty::Show,
            backdrop: Rgba::new(0, 0, 0, 0xa6),
            tile: OverviewTile::Color(DEFAULT_TILE_COLOR),
            numbers: false,
            hint_keys: *b"asdfghjklqwertyuiopzxcvbnm",
            shadow: false,
            corner_radius: 8,
            selected: Rgba::new(0xc2, 0x7a, 0xff, 0xff),
            selected_width: 4,
        }
    }
}

impl OverviewConfig {
    pub fn style(self) -> OverviewStyle {
        self.style
    }

    /// Return a copy with the requested workspace preview arrangement.
    #[must_use]
    pub fn with_style(mut self, style: OverviewStyle) -> Self {
        self.style = style;
        self
    }
    /// zero chooses the column count automatically
    pub fn columns(self) -> usize {
        usize::from(self.columns)
    }
    /// Requested gap between tiles, in logical pixels.
    pub fn gap(self) -> i32 {
        i32::from(self.gap)
    }
    /// Largest uniform workspace scale permitted in a tile.
    pub fn max_scale(self) -> f64 {
        self.max_scale
    }
    /// Which empty workspaces appear in the grid.
    pub fn empty(self) -> OverviewEmpty {
        self.empty
    }
    /// Dim color behind the grid.
    pub fn backdrop(self) -> Rgba {
        self.backdrop
    }
    /// tile background source
    pub fn tile(self) -> OverviewTile {
        self.tile
    }
    /// workspace numbers are drawn inside tiles
    pub fn numbers(self) -> bool {
        self.numbers
    }
    /// unique lowercase Latin letters used by Overview window hints
    pub fn hint_keys(&self) -> &str {
        std::str::from_utf8(&self.hint_keys)
            .unwrap_or_default()
            .trim_end_matches('\0')
    }
    /// tiles cast shadows using the global shadow style
    pub fn shadow(self) -> bool {
        self.shadow
    }
    /// retained when the wallpaper source is unavailable
    pub fn tile_color(self) -> Rgba {
        match self.tile {
            OverviewTile::Color(color) => color,
            OverviewTile::Wallpaper => DEFAULT_TILE_COLOR,
        }
    }
    /// tile background radius, in logical pixels
    pub fn corner_radius(self) -> i32 {
        i32::from(self.corner_radius)
    }
    /// Selected workspace ring color.
    pub fn selected(self) -> Rgba {
        self.selected
    }
    /// Selected workspace ring width, in logical pixels.
    pub fn selected_width(self) -> i32 {
        i32::from(self.selected_width)
    }
}

// The Lua boundary accepts only finite scale values.
impl Eq for OverviewConfig {}
