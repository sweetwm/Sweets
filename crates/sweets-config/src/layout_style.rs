use crate::LayoutKind;

/// Partial border appearance applied to tiled windows in one layout.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutBorderStyleConfig {
    width: Option<u16>,
}

impl LayoutBorderStyleConfig {
    /// Layout-specific border width, or `None` to inherit `sweets.border.width`.
    pub fn width(self) -> Option<u16> {
        self.width
    }

    pub(crate) fn set_width(&mut self, width: u16) {
        self.width = Some(width);
    }
}

/// Partial appearance applied to tiled windows while one layout is active.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStyleConfig {
    border: LayoutBorderStyleConfig,
}

impl LayoutStyleConfig {
    /// Border overrides for this layout.
    pub fn border(self) -> LayoutBorderStyleConfig {
        self.border
    }

    pub(crate) fn border_mut(&mut self) -> &mut LayoutBorderStyleConfig {
        &mut self.border
    }
}

/// Typed per-layout appearance overrides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStylesConfig {
    styles: [LayoutStyleConfig; LayoutKind::ALL.len()],
}

impl LayoutStylesConfig {
    /// Appearance overrides for `layout`.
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
    }
}
