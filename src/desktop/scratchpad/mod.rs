mod action;
mod lifecycle;
mod registry;
mod visibility;

use std::time::Instant;

use sweets_config::{ScratchpadConfig, ScratchpadName};

use super::{DesktopState, OutputId, ViewId, WorkspaceId, WorkspaceRecord, WorkspaceRef};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ScratchpadId(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ScratchpadHost {
    workspace: WorkspaceId,
    output: OutputId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RevealContext {
    output: OutputId,
    workspace: WorkspaceId,
    focused: Option<ViewId>,
    special: Option<super::SpecialId>,
}

impl RevealContext {
    fn host(self) -> ScratchpadHost {
        ScratchpadHost {
            workspace: self.workspace,
            output: self.output,
        }
    }
}

#[derive(Clone)]
struct PendingLaunch {
    generation: u64,
    deadline: Instant,
    definition: ScratchpadConfig,
}

#[derive(Clone)]
pub(super) struct Scratchpad {
    id: ScratchpadId,
    name: ScratchpadName,
    definition: Option<ScratchpadConfig>,
    workspace: WorkspaceRecord,
    root: Option<ViewId>,
    host: Option<ScratchpadHost>,
    last_host: Option<WorkspaceId>,
    pending: Option<PendingLaunch>,
    reveal: Option<RevealContext>,
}

/// one reserved startup, passed to the existing process launcher
pub(crate) struct ScratchpadLaunch {
    pub(crate) name: ScratchpadName,
    pub(crate) generation: u64,
    pub(crate) command: sweets_config::DirectCommand,
}

#[cfg(test)]
mod tests;
