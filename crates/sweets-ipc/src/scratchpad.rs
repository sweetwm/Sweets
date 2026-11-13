//! named tool inspection, without launch commands or process authority
use serde::{Deserialize, Serialize};

use crate::{OutputId, WindowId, WorkspaceId};

pub const MAX_SCRATCHPADS: usize = 16;
pub const MAX_SCRATCHPAD_NAME_BYTES: usize = 32;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScratchpadSnapshot {
    pub name: String,
    pub active: bool,
    pub startup: ScratchpadStartup,
    /// may precede map; only mapped family IDs resolve through `window`
    pub root: Option<WindowId>,
    pub family: Vec<WindowId>,
    /// the currently shown numbered host; hidden tools have no host
    pub host: Option<ScratchpadHost>,
    pub desired_visible: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScratchpadStartup {
    Idle,
    Launching,
    WaitingForMap,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScratchpadHost {
    pub workspace: WorkspaceId,
    pub output: OutputId,
}
