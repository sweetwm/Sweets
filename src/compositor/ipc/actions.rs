use sweets_ipc::{
    Action, ActionResult, CycleDirection as IpcCycleDirection, Direction, ErrorCode, FocusedResize,
    IpcError, LayoutKind as IpcLayoutKind, LayoutResetScope as IpcLayoutResetScope,
    ResizeAxis as IpcResizeAxis, ResizeDirection as IpcResizeDirection, ViewDirection, ViewId,
    ViewOutput, ViewWorkspace, WorkspaceId,
};

use crate::{
    backend::BackendOutputPowerError,
    desktop::{
        CycleDirection, Direction as DesktopDirection, LayoutResetScope, ResizeAxis,
        ResizeDirection, WorkspaceId as DesktopWorkspaceId, WorkspaceRef,
    },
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
            Action::CloseView(view) => {
                let view = self.mapped_view_id(view)?;
                let accepted = self.compositor.close_view(view);
                Some((accepted, "close request sent"))
            }
            Action::Focus(direction) => {
                self.compositor.focus_direction(direction.into());
                None
            }
            Action::FocusView(view) => {
                let view = self.mapped_view_id(view)?;
                self.compositor.focus_view(view);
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
            Action::MoveViewToOutput(ViewDirection { view, direction }) => {
                let view = self.mapped_view_id(view)?;
                let changed = self.compositor.move_view_to_output(view, direction.into());
                Some((changed, action_message(changed)))
            }
            Action::MoveViewToOutputId(ViewOutput { view, output }) => {
                validate_name(&output.0)?;
                let view = self.mapped_view_id(view)?;
                let changed = self
                    .compositor
                    .move_view_to_output_id(view, &output.0)
                    .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "output ID was not found"))?;
                Some((changed, action_message(changed)))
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
            Action::MoveViewToWorkspace(ViewWorkspace { view, workspace }) => {
                let view = self.mapped_view_id(view)?;
                let changed = self
                    .compositor
                    .move_view_to_workspace(view, workspace_id(workspace)?);
                Some((changed, action_message(changed)))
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
            Action::SetViewFloating(request) => {
                let view = self.mapped_view_id(request.view)?;
                let changed = self.compositor.set_view_floating(view, request.floating);
                Some((changed, action_message(changed)))
            }
            Action::SetViewMinimized(request) => {
                let view = self.mapped_view_id(request.view)?;
                let changed = self.compositor.set_view_minimized(view, request.minimized);
                Some((changed, action_message(changed)))
            }
            Action::SetViewMaximized(request) => {
                let view = self.mapped_view_id(request.view)?;
                let changed = self.compositor.set_view_maximized(view, request.maximized);
                Some((changed, action_message(changed)))
            }
            Action::SetViewFullscreen(request) => {
                let view = self.mapped_view_id(request.view)?;
                let changed = self
                    .compositor
                    .set_view_fullscreen(view, request.fullscreen);
                Some((changed, action_message(changed)))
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
            Action::SetLayout(layout) => {
                let changed = self.compositor.set_layout(layout_kind(layout));
                Some((changed, action_message(changed)))
            }
            Action::CycleLayout(direction) => {
                let changed = self.compositor.cycle_layout(cycle_direction(direction));
                Some((changed, action_message(changed)))
            }
            Action::ResetLayout(scope) => {
                let changed = self.compositor.reset_layout(layout_reset_scope(scope));
                Some((changed, action_message(changed)))
            }
            Action::CycleMasterPosition(direction) => {
                let changed = self
                    .compositor
                    .cycle_master_position(cycle_direction(direction));
                Some((changed, action_message(changed)))
            }
            Action::ResizeFocused(resize) => {
                let (axis, direction) = focused_resize(resize);
                let changed = self.compositor.resize_focused(axis, direction);
                Some((changed, action_message(changed)))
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
                .map(|workspace| WorkspaceFingerprint {
                    id: workspace.id.number(),
                    output: workspace.output_name,
                    active: workspace.active,
                    layout: workspace.layout,
                    master_position: workspace.master_position,
                })
                .collect(),
        }
    }

    fn mapped_view_id(&self, view: ViewId) -> Result<crate::desktop::ViewId, IpcError> {
        self.compositor
            .ipc_mapped_view_id(view.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "mapped view ID was not found"))
    }
}

#[derive(PartialEq)]
struct ActionFingerprint {
    focused: bool,
    special: (bool, Option<String>),
    views: Vec<ViewFingerprint>,
    workspaces: Vec<WorkspaceFingerprint>,
}

#[derive(PartialEq)]
struct WorkspaceFingerprint {
    id: u8,
    output: Option<String>,
    active: bool,
    layout: sweets_config::LayoutKind,
    master_position: crate::layout::MasterPosition,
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

fn layout_kind(layout: IpcLayoutKind) -> sweets_config::LayoutKind {
    match layout {
        IpcLayoutKind::Tile => sweets_config::LayoutKind::Tile,
        IpcLayoutKind::Monocle => sweets_config::LayoutKind::Monocle,
        IpcLayoutKind::Centered => sweets_config::LayoutKind::Centered,
        IpcLayoutKind::Grid => sweets_config::LayoutKind::Grid,
        IpcLayoutKind::Columns => sweets_config::LayoutKind::Columns,
        IpcLayoutKind::Deck => sweets_config::LayoutKind::Deck,
        IpcLayoutKind::Dwindle => sweets_config::LayoutKind::Dwindle,
    }
}

fn cycle_direction(direction: IpcCycleDirection) -> CycleDirection {
    match direction {
        IpcCycleDirection::Next => CycleDirection::Next,
        IpcCycleDirection::Previous => CycleDirection::Previous,
    }
}

fn layout_reset_scope(scope: IpcLayoutResetScope) -> LayoutResetScope {
    match scope {
        IpcLayoutResetScope::Current => LayoutResetScope::Current,
        IpcLayoutResetScope::All => LayoutResetScope::All,
    }
}

fn focused_resize(resize: FocusedResize) -> (ResizeAxis, ResizeDirection) {
    let axis = match resize.axis {
        IpcResizeAxis::Horizontal => ResizeAxis::Horizontal,
        IpcResizeAxis::Vertical => ResizeAxis::Vertical,
    };
    let direction = match resize.direction {
        IpcResizeDirection::Grow => ResizeDirection::Grow,
        IpcResizeDirection::Shrink => ResizeDirection::Shrink,
    };
    (axis, direction)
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

fn action_message(changed: bool) -> &'static str {
    if changed {
        "action applied"
    } else {
        "action was a no-op"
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
