use sweets_ipc::{
    Action, ActionResult, CycleDirection as IpcCycleDirection, Direction, ErrorCode, FocusedResize,
    IpcError, LayoutKind as IpcLayoutKind, LayoutResetScope as IpcLayoutResetScope,
    ResizeAxis as IpcResizeAxis, ResizeDirection as IpcResizeDirection, WindowDirection, WindowId,
    WindowOutput, WindowWorkspace, WorkspaceId,
};

use crate::{
    desktop::{
        CycleDirection, Direction as DesktopDirection, LayoutResetScope, PinOutcome, ResizeAxis,
        ResizeDirection, WorkspaceId as DesktopWorkspaceId, WorkspaceRef,
    },
    protocol::ForceCloseOutcome,
    shell::CloseOutcome,
};

use super::{State, validate_output_id};

impl State {
    pub(super) fn ipc_action(&mut self, action: Action) -> Result<ActionResult, IpcError> {
        if self.is_session_locked() && !matches!(action, Action::Quit | Action::OutputPower(_)) {
            tracing::debug!("IPC action refused while the secure session lock is active");
            return Err(IpcError::new(
                ErrorCode::Locked,
                "action is suppressed while the secure session lock is active",
            ));
        }
        let scratchpad = match &action {
            Action::ScratchpadShow(name) => Some((name, sweets_config::ScratchpadAction::Show)),
            Action::ScratchpadHide(name) => Some((name, sweets_config::ScratchpadAction::Hide)),
            Action::ScratchpadToggle(name) => Some((name, sweets_config::ScratchpadAction::Toggle)),
            Action::ScratchpadRelease(name) => {
                Some((name, sweets_config::ScratchpadAction::Release))
            }
            _ => None,
        };
        if let Some((name, action)) = scratchpad {
            return self.ipc_scratchpad_action(name, action);
        }
        if let Action::OutputTransform(request) = &action {
            validate_output_id(&request.output.0)?;
            let changed = self.ipc_output_transform(request)?;
            return Ok(action_result(changed, "output transform request applied"));
        }
        if let Action::OutputPower(request) = &action {
            let changed = self.ipc_output_power(request)?;
            return Ok(action_result(changed, "output power request applied"));
        }
        if let Action::FocusOutputId(output) = &action {
            validate_output_id(&output.0)?;
            let target = self
                .output_management_snapshot()
                .iter()
                .find(|target| target.name == output.0)
                .ok_or_else(|| {
                    tracing::debug!(
                        output = output.0,
                        "output focus refused: output ID was not found"
                    );
                    IpcError::new(ErrorCode::NotFound, "output ID was not found")
                })?;
            if !target.enabled || !self.output_is_powered(&output.0) {
                tracing::debug!(
                    output = output.0,
                    "output focus refused: monitor is disabled or powered off"
                );
                return Err(IpcError::new(
                    ErrorCode::Unavailable,
                    "output is disabled or powered off",
                ));
            }
            let changed = self.focus_output_named(&output.0);
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::SetKeyboardLayout(target) = action {
            let changed = self.ipc_set_keyboard_layout(target)?;
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::SetBindingMode(name) = &action {
            let changed = self.ipc_set_binding_mode(name)?;
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::SetOverview(open) = action {
            let changed = self
                .set_overview_open(open, None)
                .map_err(|reason| IpcError::new(ErrorCode::Unavailable, reason))?;
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::SetWindowPinned(request) = action {
            let view = self.mapped_view_id(request.window)?;
            let outcome = self.set_view_pinned(view, request.pinned).ok_or_else(|| {
                IpcError::new(ErrorCode::Locked, "window pin is suppressed by secure lock")
            })?;
            return pin_result(outcome);
        }

        if let Action::SetWindowUrgent(request) = action {
            let view = self.mapped_view_id(request.window)?;
            let changed = self.set_view_urgent(view, request.urgent);
            if !changed {
                tracing::debug!(
                    window = request.window.0,
                    urgent = request.urgent,
                    "IPC urgency request left the window unchanged"
                );
            }
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::SetWindowFloatingGeometry(request) = &action {
            let preset = super::geometry::preset(request)?;
            let view = self.mapped_view_id(request.window)?;
            let changed = self
                .set_view_floating_geometry(view, &preset)
                .map_err(|reason| IpcError::new(ErrorCode::Unavailable, reason.as_str()))?;
            return Ok(action_result(changed, action_message(changed)));
        }

        if let Action::WindowKeepAwake(request) = action {
            let view = self.mapped_view_id(request.window)?;
            let changed =
                self.set_window_keep_awake(view, request.mode == sweets_ipc::KeepAwakeMode::On);
            return Ok(action_result(changed, action_message(changed)));
        }

        let before = self.action_fingerprint();
        let special = match action {
            Action::Close => {
                return close_result(self.close_focused_window());
            }
            Action::CloseWindow(view) => {
                let view = self.mapped_view_id(view)?;
                return close_result(self.close_view(view));
            }
            Action::ForceClose => {
                let outcome = self.force_close_focused_window();
                return force_close_result(outcome);
            }
            Action::ForceCloseWindow(view) => {
                let view = self.mapped_view_id(view)?;
                let outcome = self.force_close_view(view);
                return force_close_result(outcome);
            }
            Action::Focus(direction) => {
                self.focus_direction(direction.into());
                None
            }
            Action::FocusWindow(view) => {
                let view = self.mapped_view_id(view)?;
                self.focus_view(view, crate::shell::CoverPolicy::Exit);
                None
            }
            Action::FocusOutput(direction) => {
                self.focus_output(direction.into());
                None
            }
            Action::Move(direction) => {
                self.move_focused(direction.into(), None);
                None
            }
            Action::MoveToOutput(direction) => {
                self.move_focused_to_output(
                    direction.into(),
                    crate::desktop::OutputMoveWorkspace::Visible,
                );
                None
            }
            Action::MoveToOutputKeepNumber(direction) => {
                self.move_focused_to_output(
                    direction.into(),
                    crate::desktop::OutputMoveWorkspace::KeepNumber,
                );
                None
            }
            Action::MoveWindowToOutput(WindowDirection { window, direction }) => {
                let view = self.mapped_view_id(window)?;
                let changed = self.move_view_to_output(view, direction.into());
                Some((changed, action_message(changed)))
            }
            Action::MoveWindowToOutputId(WindowOutput { window, output }) => {
                validate_output_id(&output.0)?;
                let view = self.mapped_view_id(window)?;
                let changed = self
                    .move_view_to_output_id(view, &output.0)
                    .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "output ID was not found"))?;
                Some((changed, action_message(changed)))
            }
            Action::SwitchWorkspace(workspace) => {
                self.switch_workspace(workspace_id(workspace)?);
                None
            }
            Action::CycleWorkspace(direction) => {
                self.switch_relative_workspace(cycle_direction(direction));
                None
            }
            Action::SwitchToPreviousWorkspace => {
                self.switch_to_previous_workspace();
                None
            }
            Action::MoveToWorkspace(workspace) => {
                self.move_focused_to_workspace(workspace_id(workspace)?, None);
                None
            }
            Action::MoveWindowToWorkspace(WindowWorkspace {
                window,
                workspace,
                output,
            }) => {
                let view = self.mapped_view_id(window)?;
                if let Some(output) = &output {
                    validate_output_id(&output.0)?;
                }
                let changed = self
                    .move_view_to_workspace(
                        view,
                        workspace_id(workspace)?,
                        output.as_ref().map(|output| output.0.as_str()),
                    )
                    .map_err(|reason| {
                        tracing::debug!(?reason, "targeted workspace move refused");
                        use crate::desktop::WorkspaceMoveError;
                        let (code, message) = match reason {
                            WorkspaceMoveError::OutputNotFound => {
                                (ErrorCode::NotFound, "output ID was not found")
                            }
                            WorkspaceMoveError::WorkspaceNotFound => {
                                (ErrorCode::NotFound, "workspace target was not found")
                            }
                            WorkspaceMoveError::MonitorPin => (
                                ErrorCode::Unavailable,
                                "workspace is pinned to another output",
                            ),
                        };
                        IpcError::new(code, message)
                    })?;
                Some((changed, action_message(changed)))
            }
            Action::ToggleSpecialWorkspace(name) => {
                let name = special_name(name.as_deref())?;
                self.toggle_special_workspace(&name);
                None
            }
            Action::MoveToSpecialWorkspace(name) => {
                let name = special_name(name.as_deref())?;
                self.move_focused_to_special_workspace(&name);
                None
            }
            Action::ToggleFloating => {
                self.toggle_focused_floating();
                None
            }
            Action::RaiseFloating => {
                let changed = self
                    .reorder_focused_floating(crate::desktop::FloatingStackDirection::Raise)
                    .map_err(|reason| IpcError::new(ErrorCode::Unavailable, reason.as_str()))?;
                Some((changed, action_message(changed)))
            }
            Action::LowerFloating => {
                let changed = self
                    .reorder_focused_floating(crate::desktop::FloatingStackDirection::Lower)
                    .map_err(|reason| IpcError::new(ErrorCode::Unavailable, reason.as_str()))?;
                Some((changed, action_message(changed)))
            }
            Action::SetWindowFloating(request) => {
                let view = self.mapped_view_id(request.window)?;
                let changed = self.set_view_floating(view, request.floating);
                Some((changed, action_message(changed)))
            }
            Action::SetWindowMinimized(request) => {
                let view = self.mapped_view_id(request.window)?;
                let changed = self.set_view_minimized(view, request.minimized);
                Some((changed, action_message(changed)))
            }
            Action::SetWindowMaximized(request) => {
                let view = self.mapped_view_id(request.window)?;
                let changed = self.set_view_maximized(view, request.maximized);
                Some((changed, action_message(changed)))
            }
            Action::SetWindowFullscreen(request) => {
                let view = self.mapped_view_id(request.window)?;
                let changed = self.set_view_fullscreen(view, request.fullscreen);
                Some((changed, action_message(changed)))
            }
            Action::ToggleFullscreen => {
                self.toggle_focused_fullscreen();
                None
            }
            Action::ToggleWindowedFullscreen => {
                self.toggle_focused_windowed_fullscreen();
                None
            }
            Action::ToggleMaximize => {
                self.toggle_focused_maximized();
                None
            }
            Action::Minimize => {
                self.minimize_focused();
                None
            }
            Action::RestoreMinimized => {
                self.restore_last_minimized();
                None
            }
            Action::SetLayout(layout) => {
                let changed = self.set_layout(layout_kind(layout));
                Some((changed, action_message(changed)))
            }
            Action::CycleLayout(direction) => {
                let changed = self.cycle_layout(cycle_direction(direction));
                Some((changed, action_message(changed)))
            }
            Action::ResetLayout(scope) => {
                let changed = self.reset_layout(layout_reset_scope(scope));
                Some((changed, action_message(changed)))
            }
            Action::CycleMasterPosition(direction) => {
                let changed = self.cycle_master_position(cycle_direction(direction));
                Some((changed, action_message(changed)))
            }
            Action::ResizeFocused(resize) => {
                let (axis, direction) = focused_resize(resize);
                let changed = self.resize_focused(axis, direction);
                Some((changed, action_message(changed)))
            }
            Action::Reload => {
                self.request_config_reload();
                Some((true, "configuration reload queued"))
            }
            Action::SetGamingMode(enabled) => {
                let changed = self.set_gaming_mode(enabled);
                Some((
                    changed,
                    if enabled {
                        "gaming mode on"
                    } else {
                        "gaming mode off"
                    },
                ))
            }
            Action::ToggleGamingMode => {
                let enabled = !self.gaming_mode;
                self.set_gaming_mode(enabled);
                Some((
                    true,
                    if enabled {
                        "gaming mode on"
                    } else {
                        "gaming mode off"
                    },
                ))
            }
            Action::SetDebugDamage(enabled) => {
                let changed = self.set_debug_damage(enabled);
                Some((
                    changed,
                    if enabled {
                        "damage overlay on"
                    } else {
                        "damage overlay off"
                    },
                ))
            }
            Action::ResetBindingMode => {
                let changed = self
                    .reset_binding_mode(crate::protocol::binding_mode::BindingModeReset::Control);
                Some((
                    changed,
                    if changed {
                        "returned to the default binding set"
                    } else {
                        "the default binding set was already active"
                    },
                ))
            }
            Action::Quit => {
                self.shutdown_requested = true;
                Some((true, "clean shutdown requested"))
            }
            Action::ScratchpadShow(_)
            | Action::ScratchpadHide(_)
            | Action::ScratchpadToggle(_)
            | Action::ScratchpadRelease(_)
            | Action::OutputTransform(_)
            | Action::OutputPower(_)
            | Action::FocusOutputId(_)
            | Action::SetKeyboardLayout(_)
            | Action::SetBindingMode(_)
            | Action::SetOverview(_)
            | Action::SetWindowFloatingGeometry(_)
            | Action::SetWindowPinned(_)
            | Action::SetWindowUrgent(_)
            | Action::WindowKeepAwake(_) => {
                return Err(IpcError::new(
                    ErrorCode::Internal,
                    "direct action reached the general dispatcher",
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
        let views = self.ipc_view_snapshots();
        ActionFingerprint {
            focused: views.iter().any(|view| view.active),
            selected_output: self.selected_output_name().map(str::to_owned),
            special: (
                self.special_workspace_visible(),
                self.special_workspace_output_name().map(str::to_owned),
            ),
            views: views
                .into_iter()
                .map(|view| WindowFingerprint {
                    id: view.id.number(),
                    workspace: match view.workspace {
                        WorkspaceRef::Numbered(workspace) => Some(workspace.number()),
                        WorkspaceRef::Special(_) | WorkspaceRef::Scratchpad(_) => None,
                    },
                    output: view.output_name,
                    target: view.target,
                    active: view.active,
                    floating: view.floating,
                    maximized: view.maximized,
                    minimized: view.minimized,
                    fullscreen: view.fullscreen,
                    windowed_fullscreen: view.windowed_fullscreen,
                })
                .collect(),
            workspaces: self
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

    fn mapped_view_id(&self, window: WindowId) -> Result<crate::desktop::ViewId, IpcError> {
        self.ipc_mapped_view_id(window.0).ok_or_else(|| {
            tracing::debug!(
                window = window.0,
                "IPC action refused: mapped window ID was not found"
            );
            IpcError::new(ErrorCode::NotFound, "mapped window ID was not found")
        })
    }
}

#[derive(PartialEq)]
struct ActionFingerprint {
    focused: bool,
    selected_output: Option<String>,
    special: (bool, Option<String>),
    views: Vec<WindowFingerprint>,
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
struct WindowFingerprint {
    id: u64,
    workspace: Option<u8>,
    output: Option<String>,
    target: Option<crate::layout::LayoutRect>,
    active: bool,
    floating: bool,
    maximized: bool,
    minimized: bool,
    fullscreen: bool,
    windowed_fullscreen: bool,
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
        IpcLayoutKind::Scrolling => sweets_config::LayoutKind::Scrolling,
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

/// the special workspace an action addresses; an omitted name is the default
fn special_name(name: Option<&str>) -> Result<sweets_config::SpecialName, IpcError> {
    let Some(name) = name else {
        return Ok(sweets_config::SpecialName::default());
    };
    sweets_config::SpecialName::parse(name).ok_or_else(|| {
        IpcError::new(
            ErrorCode::InvalidRequest,
            "special workspace name must be 1..=32 characters of ASCII letters, digits, `_` or `-`",
        )
    })
}

pub(super) fn action_result(changed: bool, message: &str) -> ActionResult {
    ActionResult {
        changed,
        message: message.to_owned(),
    }
}

/// a refusal is an error rather than a no-op, because a caller must be able to
/// tell a window that could not be ended from one that was
fn force_close_result(outcome: ForceCloseOutcome) -> Result<ActionResult, IpcError> {
    let code = match outcome {
        ForceCloseOutcome::Terminated { .. } => {
            return Ok(action_result(true, outcome.message()));
        }
        ForceCloseOutcome::AlreadyTerminating { .. } => {
            return Ok(action_result(false, outcome.message()));
        }
        ForceCloseOutcome::NoWindow => ErrorCode::NotFound,
        ForceCloseOutcome::X11
        | ForceCloseOutcome::NoProcess
        | ForceCloseOutcome::Compositor
        | ForceCloseOutcome::SignalFailed { .. } => ErrorCode::Unavailable,
    };
    Err(IpcError::new(code, outcome.message()))
}

fn close_result(outcome: CloseOutcome) -> Result<ActionResult, IpcError> {
    match outcome {
        CloseOutcome::Sent(_) => Ok(action_result(true, "close request sent")),
        CloseOutcome::Protected(id) => Err(IpcError::new(
            ErrorCode::Unavailable,
            format!(
                "close request for window {} refused by opening protection",
                id.number()
            ),
        )),
        CloseOutcome::NoWindow => Ok(action_result(false, "no window to close")),
        CloseOutcome::Locked => Err(IpcError::new(
            ErrorCode::Locked,
            "action is suppressed while the secure session lock is active",
        )),
    }
}

fn action_message(changed: bool) -> &'static str {
    if changed {
        "action applied"
    } else {
        "action was a no-op"
    }
}

fn pin_result(outcome: PinOutcome) -> Result<ActionResult, IpcError> {
    let code = match outcome {
        PinOutcome::Pinned | PinOutcome::Unpinned | PinOutcome::Unchanged => {
            return Ok(action_result(outcome.changed(), outcome.as_str()));
        }
        PinOutcome::Unknown => ErrorCode::NotFound,
        PinOutcome::NotFloating
        | PinOutcome::Covering
        | PinOutcome::Special
        | PinOutcome::Scratchpad
        | PinOutcome::NoOutput => ErrorCode::Unavailable,
    };
    Err(IpcError::new(code, outcome.as_str()))
}
