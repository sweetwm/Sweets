//! Workspace grid appearance and density.

pub(crate) mod lua;

use crate::Rgba;

/// Empty workspaces shown in the grid.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OverviewEmpty {
    /// Include empty numbered workspaces.
    #[default]
    Show,
    /// Omit empty workspaces except the selected one.
    Hide,
}

/// Appearance of the live workspace overview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewConfig {
    pub(crate) columns: u8,
    pub(crate) gap: u16,
    pub(crate) max_scale: f64,
    pub(crate) empty: OverviewEmpty,
    pub(crate) backdrop: Rgba,
    pub(crate) tile: Rgba,
    pub(crate) corner_radius: u8,
    pub(crate) selected: Rgba,
    pub(crate) selected_width: u8,
}

impl Default for OverviewConfig {
    fn default() -> Self {
        Self {
            columns: 0,
            gap: 32,
            max_scale: 0.5,
            empty: OverviewEmpty::Show,
            backdrop: Rgba::new(0, 0, 0, 0xa6),
            tile: Rgba::new(0x12, 0x12, 0x1c, 0xff),
            corner_radius: 8,
            selected: Rgba::new(0xc2, 0x7a, 0xff, 0xff),
            selected_width: 4,
        }
    }
}

impl OverviewConfig {
    /// Zero chooses the column count automatically.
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
    /// Tile background color.
    pub fn tile(self) -> Rgba {
        self.tile
    }
    /// Tile background radius, in logical pixels.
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
