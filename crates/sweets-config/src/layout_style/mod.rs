pub(crate) mod lua;

use crate::{LayoutKind, StyleOverride};

/// typed per-layout appearance overrides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayoutStylesConfig {
    styles: [StyleOverride; LayoutKind::ALL.len()],
}

impl LayoutStylesConfig {
    /// appearance overrides for `layout`.
    pub fn get(self, layout: LayoutKind) -> StyleOverride {
        self.styles[layout_index(layout)]
    }

    pub(crate) fn get_mut(&mut self, layout: LayoutKind) -> &mut StyleOverride {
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
