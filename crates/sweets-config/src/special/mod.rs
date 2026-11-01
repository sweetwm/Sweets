use std::sync::Arc;

pub(crate) mod lua;

use crate::Rgba;

/// selects one utility family or restores the complete special workspace
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpecialViewAction {
    Next,
    Previous,
    All,
}

/// appearance and navigation policy for the special workspace overlay
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpecialConfig {
    dim: Rgba,
    blur: bool,
    hide_on_workspace_change: bool,
}

impl SpecialConfig {
    /// color composited between the special workspace and the numbered desktop.
    pub fn dim(self) -> Rgba {
        self.dim
    }

    /// blur the numbered desktop behind the special workspace overlay
    pub const fn blur(self) -> bool {
        self.blur
    }

    /// hide the overlay when its host changes numbered workspaces
    pub const fn hide_on_workspace_change(self) -> bool {
        self.hide_on_workspace_change
    }

    pub(crate) fn set_dim(&mut self, dim: Rgba) {
        self.dim = dim;
    }

    pub(crate) fn set_blur(&mut self, blur: bool) {
        self.blur = blur;
    }

    pub(crate) fn set_hide_on_workspace_change(&mut self, hide: bool) {
        self.hide_on_workspace_change = hide;
    }
}

impl Default for SpecialConfig {
    fn default() -> Self {
        Self {
            dim: Rgba::new(0x00, 0x00, 0x00, 0xa6),
            blur: false,
            hide_on_workspace_change: false,
        }
    }
}

/// number of distinct special workspaces one session may hold
pub const MAX_SPECIAL_WORKSPACES: usize = 16;

/// longest special workspace name, in bytes
const MAX_NAME_BYTES: usize = 32;

/// validated name of one special workspace
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SpecialName(Arc<str>);

impl SpecialName {
    /// name the unnamed `special_toggle` and `special_move` forms resolve to
    pub const DEFAULT: &'static str = "default";

    /// validates one name, returning `None` when it is not a plain identifier
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return None;
        }
        name.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            .then(|| Self(Arc::from(name)))
    }

    /// the name as written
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
