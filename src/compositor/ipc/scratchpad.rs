//! one registry projection for exact queries and bounded invalidation
use sweets_config::ScratchpadName;
use sweets_ipc::{ErrorCode, IpcError, ScratchpadHost, ScratchpadSnapshot, ScratchpadStartup};

use super::{State, bounded, bounded_count};

impl State {
    pub(super) fn ipc_scratchpad(&self, name: &str) -> Result<ScratchpadSnapshot, IpcError> {
        let name = scratchpad_name(name)?;
        let entry = self
            .scratchpad_snapshot(&name)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "scratchpad name was not found"))?;
        project(entry)
    }

    pub(super) fn ipc_scratchpads(&self) -> Result<Vec<ScratchpadSnapshot>, IpcError> {
        let entries = self.scratchpad_snapshots();
        bounded_count(
            entries.len(),
            sweets_ipc::MAX_SCRATCHPADS,
            "scratchpad registry",
        )?;
        bounded_count(
            entries.iter().map(|entry| entry.family.len()).sum(),
            sweets_ipc::MAX_WINDOWS,
            "scratchpad family windows",
        )?;
        entries.into_iter().map(project).collect()
    }

    pub(super) fn ipc_scratchpad_action(
        &mut self,
        name: &str,
        action: sweets_config::ScratchpadAction,
    ) -> Result<sweets_ipc::ActionResult, IpcError> {
        if self.session_lock_requested() {
            return Err(IpcError::new(
                ErrorCode::Locked,
                "scratchpad action is suppressed by secure lock",
            ));
        }
        let name = scratchpad_name(name)?;
        let changed = self
            .apply_scratchpad_request(&name, action, std::time::Duration::ZERO)
            .map_err(|error| {
                use crate::protocol::ScratchpadRequestError;
                let (code, message) = match error {
                    ScratchpadRequestError::Locked => (
                        ErrorCode::Locked,
                        "scratchpad action is suppressed by secure lock",
                    ),
                    ScratchpadRequestError::Unknown => {
                        (ErrorCode::NotFound, "scratchpad name was not found")
                    }
                    ScratchpadRequestError::Unavailable(reason) => (ErrorCode::Unavailable, reason),
                };
                IpcError::new(code, message)
            })?;
        Ok(super::actions::action_result(
            changed,
            if changed {
                "scratchpad request applied"
            } else {
                "scratchpad request was a no-op"
            },
        ))
    }
}

fn scratchpad_name(name: &str) -> Result<ScratchpadName, IpcError> {
    ScratchpadName::parse(name).ok_or_else(|| {
        IpcError::new(
            ErrorCode::InvalidRequest,
            "scratchpad name must be 1..=32 ASCII letters, digits, `_` or `-`",
        )
    })
}

fn project(entry: crate::desktop::ScratchpadSnapshot) -> Result<ScratchpadSnapshot, IpcError> {
    bounded_count(
        entry.family.len(),
        sweets_ipc::MAX_WINDOWS,
        "scratchpad family windows",
    )?;
    Ok(ScratchpadSnapshot {
        name: entry.name.to_string(),
        active: entry.active,
        startup: match entry.startup {
            crate::desktop::ScratchpadStartup::Idle => ScratchpadStartup::Idle,
            crate::desktop::ScratchpadStartup::Launching => ScratchpadStartup::Launching,
            crate::desktop::ScratchpadStartup::WaitingForMap => ScratchpadStartup::WaitingForMap,
        },
        root: entry.root.map(|id| sweets_ipc::WindowId(id.number())),
        family: entry
            .family
            .into_iter()
            .map(|id| sweets_ipc::WindowId(id.number()))
            .collect(),
        host: entry.host.map(|(workspace, output)| ScratchpadHost {
            workspace: sweets_ipc::WorkspaceId(workspace.number()),
            output: sweets_ipc::OutputId(bounded(&output)),
        }),
        desired_visible: entry.desired_visible,
    })
}
