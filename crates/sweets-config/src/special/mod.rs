use std::sync::Arc;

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

/// Number of distinct special workspaces one session may hold
pub const MAX_SPECIAL_WORKSPACES: usize = 16;

/// Longest special workspace name, in bytes
const MAX_NAME_BYTES: usize = 32;

/// Validated name of one special workspace
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SpecialName(Arc<str>);

impl SpecialName {
    /// Name the unnamed `special_toggle` and `special_move` forms resolve to
    pub const DEFAULT: &'static str = "default";

    /// Validates one name, returning `None` when it is not a plain identifier
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return None;
        }
        name.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            .then(|| Self(Arc::from(name)))
    }

    /// The name as written
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for SpecialName {
    fn default() -> Self {
        Self(Arc::from(Self::DEFAULT))
    }
}

impl std::fmt::Display for SpecialName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}
