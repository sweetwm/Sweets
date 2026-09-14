pub(crate) mod lua;

use crate::{CornerRadius, Edges, LayoutKind};

/// partial border appearance applied to tiled windows in one layout.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutBorderStyleConfig {
    width: Option<u16>,
}

impl LayoutBorderStyleConfig {
    /// layout-specific border width, or `None` to inherit `sweets.border.width`.
    pub fn width(self) -> Option<u16> {
        self.width
    }

    pub(crate) fn set_width(&mut self, width: u16) {
        self.width = Some(width);
    }
}

/// partial gap appearance applied to tiled windows in one layout.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutGapsStyleConfig {
    inner: Option<u16>,
    outer: Option<Edges>,
    smart: Option<bool>,
}

impl LayoutGapsStyleConfig {
    /// layout-specific inner gap, or `None` to inherit `sweets.gaps.inner`
    pub fn inner(self) -> Option<u16> {
        self.inner
    }

    /// layout-specific per-edge outer gap, or `None` to inherit `sweets.gaps.outer`
    pub fn outer(self) -> Option<Edges> {
        self.outer
    }

    /// layout-specific smart-gap policy, or `None` to inherit `sweets.gaps.smart`
    pub fn smart(self) -> Option<bool> {
        self.smart
    }

    pub(crate) fn set_inner(&mut self, inner: u16) {
        self.inner = Some(inner);
    }

    pub(crate) fn set_outer(&mut self, outer: Edges) {
        self.outer = Some(outer);
    }

    pub(crate) fn set_smart(&mut self, smart: bool) {
        self.smart = Some(smart);
    }
}

/// partial managed-window appearance applied to tiled windows in one layout.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutWindowStyleConfig {
    corner_radius: Option<CornerRadius>,
}

impl LayoutWindowStyleConfig {
    /// layout-specific corner radius, or `None` to inherit `sweets.window.corner_radius`.
    pub fn corner_radius(self) -> Option<CornerRadius> {
        self.corner_radius
    }

    pub(crate) fn set_corner_radius(&mut self, radius: CornerRadius) {
        self.corner_radius = Some(radius);
    }
}

/// partial appearance applied to tiled windows while one layout is active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStyleConfig {
    border: LayoutBorderStyleConfig,
    gaps: LayoutGapsStyleConfig,
    window: LayoutWindowStyleConfig,
}

impl LayoutStyleConfig {
    /// border overrides for this layout.
    pub fn border(self) -> LayoutBorderStyleConfig {
        self.border
    }

    /// gap overrides for this layout.
    pub fn gaps(self) -> LayoutGapsStyleConfig {
        self.gaps
    }

    /// managed-window overrides for this layout.
    pub fn window(self) -> LayoutWindowStyleConfig {
        self.window
    }

    pub(crate) fn border_mut(&mut self) -> &mut LayoutBorderStyleConfig {
        &mut self.border
    }

    pub(crate) fn gaps_mut(&mut self) -> &mut LayoutGapsStyleConfig {
        &mut self.gaps
    }

    pub(crate) fn window_mut(&mut self) -> &mut LayoutWindowStyleConfig {
        &mut self.window
    }
}

/// typed per-layout appearance overrides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStylesConfig {
    styles: [LayoutStyleConfig; LayoutKind::ALL.len()],
}

impl LayoutStylesConfig {
    /// appearance overrides for `layout`.
    pub fn get(self, layout: LayoutKind) -> LayoutStyleConfig {
        self.styles[layout_index(layout)]
    }

    pub(crate) fn get_mut(&mut self, layout: LayoutKind) -> &mut LayoutStyleConfig {
        &mut self.styles[layout_index(layout)]
    }
}

pub(crate) const fn layout_index(layout: LayoutKind) -> usize {
    match layout {
        LayoutKind::Tile => 0,
        LayoutKind::Monocle => 1,
        LayoutKind::Centered => 2,
        LayoutKind::Grid => 3,
        LayoutKind::Columns => 4,
        LayoutKind::Deck => 5,
        LayoutKind::Dwindle => 6,
        LayoutKind::Scrolling => 7,
    }
}
