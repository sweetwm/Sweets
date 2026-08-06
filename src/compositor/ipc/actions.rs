use sweets_ipc::{Action, ActionResult, Direction, ErrorCode, IpcError, WorkspaceId};

use crate::{
    backend::BackendOutputPowerError,
    desktop::{Direction as DesktopDirection, WorkspaceId as DesktopWorkspaceId, WorkspaceRef},
};

use super::{RuntimeState, bounded};

impl RuntimeState {
    pub(super) fn ipc_action(&mut self, action: Action) -> Result<ActionResult, IpcError> {
        if self.compositor.is_session_locked() && !matches!(action, Action::Quit) {
            return Err(IpcError::new(
                ErrorCode::Locked,
                "action is suppressed while the secure session lock is active",
            ));
        }
        if let Action::OutputPower(request) = &action {
            validate_name(&request.output.0)?;
            let changed = self
                .backend
                .set_output_power(&request.output.0, request.powered)
                .map_err(|error| {
                    let code = match &error {
                        BackendOutputPowerError::UnknownOutput(_) => ErrorCode::NotFound,
                        BackendOutputPowerError::Native(_) => ErrorCode::Unavailable,
                    };
                    IpcError::new(code, bounded(&error.to_string()))
                })?;
            self.compositor
                .output_power_applied(&request.output.0, request.powered);
            self.sync_output_administration();
            return Ok(action_result(changed, "output power request applied"));
        }

        let before = self.action_fingerprint();
        let special = match action {
            Action::Close => {
                let focused = before.focused;
                self.compositor.close_focused_window();
                Some((focused, "close request sent"))
            }
            Action::Focus(direction) => {
                self.compositor.focus_direction(direction.into());
                None
            }
            Action::FocusOutput(direction) => {
                self.compositor.focus_output(direction.into());
                None
            }
            Action::Move(direction) => {
                self.compositor.move_focused(direction.into());
                None
            }
            Action::MoveToOutput(direction) => {
                self.compositor.move_focused_to_output(direction.into());
                None
            }
            Action::SwitchWorkspace(workspace) => {
                self.compositor.switch_workspace(workspace_id(workspace)?);
                None
            }
            Action::MoveToWorkspace(workspace) => {
                self.compositor
                    .move_focused_to_workspace(workspace_id(workspace)?);
                None
            }
            Action::ToggleSpecialWorkspace => {
                self.compositor.toggle_special_workspace();
                None
            }
            Action::MoveToSpecialWorkspace => {
                self.compositor.move_focused_to_special_workspace();
                None
            }
            Action::ToggleFloating => {
                self.compositor.toggle_focused_floating();
                None
            }
            Action::ToggleFullscreen => {
                self.compositor.toggle_focused_fullscreen();
                None
            }
            Action::ToggleMaximize => {
                self.compositor.toggle_focused_maximized();
                None
            }
            Action::Minimize => {
                self.compositor.minimize_focused();
                None
            }
            Action::RestoreMinimized => {
                self.compositor.restore_last_minimized();
                None
            }
            Action::Reload => {
                self.request_config_reload();
                Some((true, "configuration reload queued"))
            }
            Action::Quit => {
                self.shutdown_requested = true;
                Some((true, "clean shutdown requested"))
            }
            Action::OutputPower(_) => {
                return Err(IpcError::new(
                    ErrorCode::Internal,
                    "output power action reached the general dispatcher",
                ));
            }
        };
        if let Some((changed, message)) = special {
            return Ok(action_result(changed, message));
        }
        let changed = before != self.action_fingerprint();
        Ok(action_result(
            changed,
            if changed {
                "action applied"
            } else {
                "action was a no-op"
            },
        ))
    }

    fn action_fingerprint(&self) -> ActionFingerprint {
        let views = self.compositor.ipc_view_snapshots();
        ActionFingerprint {
            focused: views.iter().any(|view| view.active),
            special: (
                self.compositor.special_workspace_visible(),
                self.compositor
                    .special_workspace_output_name()
                    .map(str::to_owned),
            ),
            views: views
                .into_iter()
                .map(|view| ViewFingerprint {
                    id: view.id.number(),
                    workspace: match view.workspace {
                        WorkspaceRef::Numbered(workspace) => Some(workspace.number()),
                        WorkspaceRef::Special => None,
                    },
                    output: view.output_name,
                    target: view.target,
                    active: view.active,
                    floating: view.floating,
                    maximized: view.maximized,
                    minimized: view.minimized,
                    fullscreen: view.fullscreen,
                })
                .collect(),
            workspaces: self
                .compositor
                .ipc_workspace_snapshots()
                .into_iter()
                .map(|workspace| {
                    (
                        workspace.id.number(),
                        workspace.output_name,
                        workspace.active,
                    )
                })
                .collect(),
        }
    }
}

#[derive(PartialEq)]
struct ActionFingerprint {
    focused: bool,
    special: (bool, Option<String>),
    views: Vec<ViewFingerprint>,
    workspaces: Vec<(u8, Option<String>, bool)>,
}

#[derive(PartialEq)]
struct ViewFingerprint {
    id: u64,
    workspace: Option<u8>,
    output: Option<String>,
    target: Option<crate::layout::LayoutRect>,
    active: bool,
    floating: bool,
    maximized: bool,
    minimized: bool,
    fullscreen: bool,
}

impl From<Direction> for DesktopDirection {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::Left => Self::Left,
            Direction::Right => Self::Right,
            Direction::Up => Self::Up,
            Direction::Down => Self::Down,
        }
    }
}

fn workspace_id(workspace: WorkspaceId) -> Result<DesktopWorkspaceId, IpcError> {
    DesktopWorkspaceId::from_number(workspace.0).ok_or_else(|| {
        IpcError::new(
            ErrorCode::InvalidRequest,
            "workspace must be between 1 and 10",
        )
    })
}

fn action_result(changed: bool, message: &str) -> ActionResult {
    ActionResult {
        changed,
        message: message.to_owned(),
    }
}

fn validate_name(name: &str) -> Result<(), IpcError> {
    if name.is_empty() || name.len() > sweets_ipc::MAX_STRING_BYTES {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "output name is empty or exceeds the string limit",
        ));
    }
    Ok(())
}
