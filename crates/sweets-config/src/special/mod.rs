pub(crate) mod lua;

use crate::Rgba;

/// Visual policy for the private special workspace overlay.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpecialConfig {
    dim: Rgba,
}

impl SpecialConfig {
    /// Color composited between the special workspace and the numbered desktop.
    pub fn dim(self) -> Rgba {
        self.dim
    }

    pub(crate) fn set_dim(&mut self, dim: Rgba) {
        self.dim = dim;
    }
}

impl Default for SpecialConfig {
    fn default() -> Self {
        Self {
            dim: Rgba::new(0x00, 0x00, 0x00, 0xa6),
        }
    }
}
