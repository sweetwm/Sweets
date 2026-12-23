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
        self.styles[layout.style_index()]
    }

    pub(crate) fn get_mut(&mut self, layout: LayoutKind) -> &mut StyleOverride {
        &mut self.styles[layout.style_index()]
    }
}
