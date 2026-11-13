//! logical registry inspection shared by query and event projections
use super::{DesktopState, Scratchpad, ScratchpadName, ViewId, WorkspaceRef};
use crate::desktop::WorkspaceId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScratchpadStartup {
    Idle,
    Launching,
    WaitingForMap,
}

pub(crate) struct ScratchpadSnapshot {
    pub(crate) name: ScratchpadName,
    pub(crate) active: bool,
    pub(crate) startup: ScratchpadStartup,
    pub(crate) root: Option<ViewId>,
    pub(crate) family: Vec<ViewId>,
    pub(crate) host: Option<(WorkspaceId, String)>,
    pub(crate) desired_visible: bool,
}

impl DesktopState {
    pub(crate) fn scratchpad_snapshot(&self, name: &ScratchpadName) -> Option<ScratchpadSnapshot> {
        self.scratchpads
            .iter()
            .find(|entry| &entry.name == name)
            .map(|entry| self.inspect_scratchpad(entry))
    }

    pub(crate) fn scratchpad_snapshots(&self) -> Vec<ScratchpadSnapshot> {
        self.scratchpads
            .iter()
            .map(|entry| self.inspect_scratchpad(entry))
            .collect()
    }

    fn inspect_scratchpad(&self, entry: &Scratchpad) -> ScratchpadSnapshot {
        let startup = if entry.root.is_some_and(|root| !self.is_mapped(root)) {
            ScratchpadStartup::WaitingForMap
        } else if entry.pending.is_some() {
            ScratchpadStartup::Launching
        } else {
            ScratchpadStartup::Idle
        };
        let host = self.scratchpad_output(entry.id).and_then(|output| {
            let host = entry.host?;
            let output = self
                .outputs
                .iter()
                .find(|candidate| candidate.id == output)?;
            Some((host.workspace, output.name.clone()))
        });
        ScratchpadSnapshot {
            name: entry.name.clone(),
            active: entry.definition.is_some(),
            startup,
            root: entry.root,
            family: self
                .views
                .iter()
                .filter(|view| view.workspace == WorkspaceRef::Scratchpad(entry.id))
                .map(|view| view.id)
                .collect(),
            host,
            desired_visible: entry.host.is_some() || entry.reveal.is_some(),
        }
    }
}
