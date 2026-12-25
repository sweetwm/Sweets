use crate::backend::OutputHeadSnapshot;
use sweets_ipc::{
    BatchItemData, BatchItemOutcome, BatchItemResult, BatchQuery, BatchQueryItem, BatchResult,
    Capabilities, CornerRadiusSnapshot, ErrorCode, ExcludedRuleSnapshot, InputId, IpcError,
    LayerAppearanceSnapshot, LayerBlurMode, LayerBlurPolicy, LayerGeometrySnapshot, LayerId,
    LayerKeyboardInteractivity, LayerKind, LayerSnapshot, LayoutKind, MasterPosition,
    MatchedRuleSnapshot, ModeSnapshot, OpeningPolicySnapshot, OutputId, OutputSnapshot,
    PROTOCOL_VERSION, PointerSnapshot, RuleAnchor, RuleBackend, RuleDiagnostic,
    RuleIdentitySnapshot, RuleLengthSnapshot, RuleLengthUnit, RuleMatcherSnapshot,
    RuleMonitorSelectorSnapshot, RulePositionSnapshot, RulePredicatesSnapshot, RuleSizeSnapshot,
    RuleStacking, RuleStringPredicate, SpecialWorkspaceSnapshot, StringMatchSnapshot, Transform,
    WindowIconBufferSnapshot, WindowIconPixelFormat, WindowIconPixelsSnapshot, WindowIconQuery,
    WindowIconSnapshot, WindowId, WindowKind, WindowRuleSnapshot, WindowSnapshot, WorkspaceId,
    WorkspaceSelector, WorkspaceSnapshot,
};

use super::{State, bounded, bounded_count, validate_input_id, validate_output_id};

impl State {
    pub(super) fn ipc_captures(&self) -> Result<Vec<sweets_ipc::CaptureSnapshot>, IpcError> {
        let mut captures = self.capture_snapshots();
        bounded_count(captures.len(), sweets_ipc::MAX_CAPTURES, "live captures")?;
        for capture in &mut captures {
            if let sweets_ipc::CaptureTarget::Output(id) = &mut capture.target {
                id.0 = bounded(&id.0);
            }
        }
        Ok(captures)
    }

    pub(super) fn ipc_window_appearance(
        &self,
        window: WindowId,
    ) -> Result<sweets_ipc::WindowAppearanceSnapshot, IpcError> {
        let state = self
            .ipc_appearance_snapshot(window.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "mapped window ID was not found"))?;
        Ok(sweets_ipc::WindowAppearanceSnapshot {
            window: WindowId(state.id.number()),
            generation: state.generation,
            identity: state.identity.map(rule_identity_snapshot),
            visually_focused: state.visually_focused,
            dragged: state.dragged,
            gaming_mode: state.gaming_mode,
            opacity: sweets_ipc::WindowOpacitySnapshot {
                focused: state.focused_opacity,
                unfocused: state.unfocused_opacity,
                dragged: state.dragged_opacity,
                target: state.opacity_target,
                forced_opaque: state.forced_opaque,
                dim: state.dim,
            },
            blur: sweets_ipc::WindowBlurSnapshot {
                rule: state.blur_rule,
                mode: match state.blur_mode {
                    sweets_config::BlurMode::Optimized => sweets_ipc::WindowBlurMode::Optimized,
                    sweets_config::BlurMode::Scene => sweets_ipc::WindowBlurMode::Scene,
                },
                global_enabled: state.blur.enabled(),
                forced: state.blur.enabled() && state.blur_rule == Some(true),
                protocol_allowed: state.blur.enabled() && state.blur_rule != Some(false),
            },
            border: sweets_ipc::WindowBorderSnapshot {
                width: state.border_width,
                rule_width: state.border_rule_width,
                colors: state
                    .border_paint
                    .stops()
                    .iter()
                    .map(|color| color.channels())
                    .collect(),
                angle: state.border_paint.angle(),
                space: crate::config::ipc_gradient_space(state.border_paint.space()),
                span: crate::config::ipc_gradient_span(state.border_paint.span()),
                corner_radius: state.corner_radius.map(corner_radius_snapshot),
            },
            shadow: sweets_ipc::WindowShadowSnapshot {
                rule: state.shadow_rule,
                global_enabled: state.shadow_enabled,
                effective: state.shadow_effective,
            },
        })
    }

    pub(super) fn ipc_runtime_status(&self) -> crate::ipc::ObservedStatus {
        crate::ipc::ObservedStatus {
            overview: sweets_ipc::OverviewSnapshot {
                open: self.overview_open(),
                owns_input: self.overview_owns_input(),
            },
            gaming_mode: self.gaming_mode,
            selected_output: self
                .selected_output_name()
                .map(|name| OutputId(bounded(name))),
            binding_mode: self.binding_mode().map(bounded),
            shortcuts_inhibited: self.shortcuts_inhibited_for_keyboard_focus(),
        }
    }

    pub(super) fn ipc_outputs(&self) -> Result<Vec<OutputSnapshot>, IpcError> {
        let outputs = self.output_management_snapshot();
        bounded_count(outputs.len(), sweets_ipc::MAX_OUTPUTS, "outputs")?;
        Ok(outputs.iter().map(output_snapshot).collect())
    }

    pub(super) fn ipc_output(&self, output: OutputId) -> Result<OutputSnapshot, IpcError> {
        validate_output_id(&output.0)?;
        let snapshot = self
            .output_management_snapshot()
            .iter()
            .find(|snapshot| snapshot.name == output.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "output ID was not found"))?;
        Ok(output_snapshot(snapshot))
    }

    pub(super) fn ipc_workspaces(&self) -> Result<Vec<WorkspaceSnapshot>, IpcError> {
        let snapshots = self.ipc_workspace_snapshots();
        bounded_count(snapshots.len(), sweets_ipc::MAX_WORKSPACES, "workspaces")?;
        bounded_count(
            snapshots
                .iter()
                .map(|snapshot| snapshot.windows.len())
                .sum(),
            sweets_ipc::MAX_WINDOWS,
            "workspace windows",
        )?;
        snapshots.into_iter().map(workspace_snapshot).collect()
    }

    pub(super) fn ipc_workspace(
        &self,
        selector: WorkspaceSelector,
    ) -> Result<WorkspaceSnapshot, IpcError> {
        if !(1..=sweets_config::WORKSPACE_COUNT_MAX).contains(&selector.number.0) {
            return Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "workspace must be between 1 and 10",
            ));
        }
        if let Some(output) = selector.output.as_ref() {
            validate_output_id(&output.0)?;
        }
        self.ipc_workspace_snapshot(
            selector.number.0,
            selector.output.as_ref().map(|output| output.0.as_str()),
        )
        .map_err(|error| match error {
            crate::desktop::WorkspaceSnapshotError::Ambiguous => IpcError::new(
                ErrorCode::Ambiguous,
                "workspace number is ambiguous; provide an output ID",
            ),
            crate::desktop::WorkspaceSnapshotError::OutputNotFound => {
                IpcError::new(ErrorCode::NotFound, "output ID was not found")
            }
        })?
        .map(workspace_snapshot)
        .transpose()?
        .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "workspace target was not found"))
    }

    pub(super) fn ipc_pointer(&self) -> Result<PointerSnapshot, IpcError> {
        let (location, output) = self.ipc_pointer_state();
        if !location.x.is_finite() || !location.y.is_finite() {
            return Err(IpcError::new(
                ErrorCode::Internal,
                "pointer position is not finite",
            ));
        }
        Ok(PointerSnapshot {
            x: location.x,
            y: location.y,
            output: output.map(|name| OutputId(bounded(&name))),
        })
    }

    pub(super) fn ipc_keyboard(&mut self) -> Result<sweets_ipc::KeyboardSnapshot, IpcError> {
        let track_layout = match self.active_config.current().keyboard().track_layout() {
            sweets_config::KeyboardTrackLayout::Global => sweets_ipc::KeyboardTrackLayout::Global,
            sweets_config::KeyboardTrackLayout::Window => sweets_ipc::KeyboardTrackLayout::Window,
        };
        let keyboard = self.keyboard();
        // Read only: neither XKB context mutation nor a protocol callback occurs
        // while the keymap guard is held. Direct virtual-keyboard delivery does
        // not replace the seat's XKB state
        keyboard.with_xkb_state(self, |context| {
            let xkb = match context.xkb().lock() {
                Ok(xkb) => xkb,
                Err(poisoned) => poisoned.into_inner(),
            };
            bounded_count(
                xkb.layouts().count(),
                sweets_ipc::MAX_KEYBOARD_LAYOUTS,
                "keyboard layouts",
            )?;
            Ok(sweets_ipc::KeyboardSnapshot {
                layouts: xkb
                    .layouts()
                    .map(|layout| bounded(xkb.layout_name(layout)))
                    .collect(),
                active_layout: xkb.active_layout().0,
                track_layout,
            })
        })
    }

    pub(super) fn ipc_batch(
        &mut self,
        batch: BatchQuery,
        handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<BatchResult, IpcError> {
        validate_batch(&batch)?;
        let sequence = self.synchronize_ipc_sequence(handle)?;
        let mut frame_now = None;
        let items = batch
            .items
            .into_iter()
            .map(|query| {
                let result = match &query {
                    BatchQueryItem::Window(window) => self
                        .ipc_window(*window)
                        .map(Box::new)
                        .map(BatchItemData::Window),
                    BatchQueryItem::Output(output) => {
                        self.ipc_output(output.clone()).map(BatchItemData::Output)
                    }
                    BatchQueryItem::Workspace(workspace) => self
                        .ipc_workspace(workspace.clone())
                        .map(BatchItemData::Workspace),
                    BatchQueryItem::Input(input) => self
                        .ipc_input(input.clone())
                        .map(|input| BatchItemData::Input(Box::new(input))),
                    BatchQueryItem::Frame(output) => {
                        let now = *frame_now.get_or_insert_with(crate::frame::monotonic_now);
                        self.ipc_frame_at(output.clone(), now)
                            .map(|frame| BatchItemData::Frame(Box::new(frame)))
                    }
                };
                BatchItemResult {
                    query,
                    outcome: match result {
                        Ok(value) => BatchItemOutcome::Success(value),
                        Err(error) => BatchItemOutcome::Error(error),
                    },
                }
            })
            .collect();
        Ok(BatchResult { sequence, items })
    }

    pub(super) fn ipc_windows(&self) -> Result<Vec<WindowSnapshot>, IpcError> {
        let snapshots = self.ipc_view_snapshots();
        bounded_count(snapshots.len(), sweets_ipc::MAX_WINDOWS, "windows")?;
        let groups = self.ipc_group_memberships();
        let scrolling = self.ipc_scrolling_positions();
        Ok(snapshots
            .into_iter()
            .map(|snapshot| {
                let group = groups.get(&snapshot.id).copied();
                let position = scrolling.get(&snapshot.id).copied();
                let identifier = self.ipc_toplevel_identifier(snapshot.id);
                window_snapshot(snapshot, group, position, identifier)
            })
            .collect())
    }

    pub(super) fn ipc_layers(&self) -> Result<Vec<LayerSnapshot>, IpcError> {
        let mut snapshots = self.ipc_layer_snapshots();
        bounded_count(snapshots.len(), sweets_ipc::MAX_LAYERS, "layers")?;
        snapshots.sort_by_key(|snapshot| snapshot.id);
        let blur = self.active_config.current().blur();
        Ok(snapshots
            .into_iter()
            .map(|snapshot| layer_snapshot(snapshot, blur))
            .collect())
    }

    pub(super) fn ipc_window(&self, window: WindowId) -> Result<WindowSnapshot, IpcError> {
        self.ipc_view_snapshot(window.0)
            .map(|snapshot| {
                let group = self.ipc_group_membership(snapshot.id);
                let position = self.ipc_scrolling_position(snapshot.id);
                let identifier = self.ipc_toplevel_identifier(snapshot.id);
                window_snapshot(snapshot, group, position, identifier)
            })
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "mapped window ID was not found"))
    }

    /// one window's icon pixels. The window resolves through the same singular
    /// owner the `window` query uses, so the two can never disagree about which
    /// windows exist or which buffers they declared
    pub(super) fn ipc_window_icon(
        &self,
        query: WindowIconQuery,
    ) -> Result<WindowIconPixelsSnapshot, IpcError> {
        validate_window_icon_query(&query)?;
        let icon = self
            .ipc_view_snapshot(query.window.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "mapped window ID was not found"))?
            .icon
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "window has no committed icon"))?;
        let buffer = select_window_icon_buffer(icon.buffers(), &query)?;
        match buffer.pixels() {
            crate::shell::ViewIconPixels::Retained(pixels) => Ok(WindowIconPixelsSnapshot {
                window: query.window,
                size: buffer.size(),
                scale: buffer.scale(),
                format: WindowIconPixelFormat::Rgba8888Premultiplied,
                data: sweets_ipc::encode_base64(pixels),
            }),
            crate::shell::ViewIconPixels::TooLarge => Err(IpcError::new(
                ErrorCode::LimitExceeded,
                "icon buffer's pixels exceed what this compositor retains for transport",
            )),
            crate::shell::ViewIconPixels::Unsupported => Err(IpcError::new(
                ErrorCode::Unavailable,
                "icon buffer format is not one this compositor converts",
            )),
        }
    }

    /// every live special workspace, so one round trip answers which
    /// scratchpads exist and what each holds
    pub(super) fn ipc_special_workspaces(&self) -> Result<Vec<SpecialWorkspaceSnapshot>, IpcError> {
        self.special_workspaces()
            .into_iter()
            .map(|(name, output, views)| {
                bounded_count(
                    views.len(),
                    sweets_ipc::MAX_WINDOWS,
                    "special workspace windows",
                )?;
                Ok(SpecialWorkspaceSnapshot {
                    name: name.to_string(),
                    visible: output.is_some(),
                    output: output.map(|name| OutputId(bounded(name))),
                    windows: views
                        .into_iter()
                        .map(|view| WindowId(view.number()))
                        .collect(),
                })
            })
            .collect()
    }

    pub(super) fn ipc_window_rule(&self, window: WindowId) -> Result<WindowRuleSnapshot, IpcError> {
        let snapshot = self
            .ipc_rule_snapshot(window.0, self.active_config.current().window_rules())
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "mapped window ID was not found"))?;
        let identity = snapshot.identity;
        let mut diagnostics = Vec::with_capacity(3);
        if let Some(error) = snapshot.resolution_error {
            diagnostics.push(match error {
                sweets_config::RuleResolutionError::WorkspaceMonitorConflict => {
                    RuleDiagnostic::WorkspaceMonitorConflict
                }
                sweets_config::RuleResolutionError::TiledGeometryConflict => {
                    RuleDiagnostic::TiledGeometryConflict
                }
                sweets_config::RuleResolutionError::MaximizedFullscreenConflict => {
                    RuleDiagnostic::MaximizedFullscreenConflict
                }
            });
        }
        if snapshot.monitor_missing {
            diagnostics.push(RuleDiagnostic::MonitorUnavailable);
        }
        if snapshot.geometry_deferred {
            diagnostics.push(RuleDiagnostic::GeometryDeferred);
        }
        Ok(WindowRuleSnapshot {
            tearing: snapshot.tearing,
            window: WindowId(snapshot.id.number()),
            generation: snapshot.generation,
            identity: rule_identity_snapshot(&identity),
            policy: opening_policy_snapshot(&snapshot.policy),
            workspace_floating_default: snapshot.workspace_floating_default.map(WorkspaceId),
            group_enabled: snapshot.group_enabled,
            group_after: snapshot.group_after.map(|id| WindowId(id.number())),
            matched: matched_rule_snapshots(&snapshot.rules, &identity),
            excluded: excluded_rule_snapshots(&snapshot.rules, &identity),
            diagnostics,
        })
    }

    pub(super) fn ipc_inputs(&self) -> Result<Vec<sweets_ipc::InputSnapshot>, IpcError> {
        let snapshots = self.backend.input_snapshots();
        bounded_count(snapshots.len(), sweets_ipc::MAX_INPUTS, "inputs")?;
        Ok(snapshots)
    }

    pub(super) fn ipc_input(&self, input: InputId) -> Result<sweets_ipc::InputSnapshot, IpcError> {
        validate_input_id(&input.0)?;
        self.backend
            .input_snapshot(&input.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "input ID was not found"))
    }

    pub(super) fn ipc_frame(
        &self,
        output: OutputId,
    ) -> Result<sweets_ipc::FrameClockSnapshot, IpcError> {
        self.ipc_frame_at(output, crate::frame::monotonic_now())
    }

    fn ipc_frame_at(
        &self,
        output: OutputId,
        now: std::time::Duration,
    ) -> Result<sweets_ipc::FrameClockSnapshot, IpcError> {
        validate_output_id(&output.0)?;
        self.frame_clock_snapshot(&output.0, now)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "output ID was not found"))
    }
}

fn rule_identity_snapshot(identity: &sweets_config::ViewIdentity) -> RuleIdentitySnapshot {
    RuleIdentitySnapshot {
        backend: match identity.backend() {
            sweets_config::ViewBackend::Xdg => RuleBackend::Xdg,
            sweets_config::ViewBackend::XWayland => RuleBackend::Xwayland,
        },
        app_id: identity.app_id().map(bounded),
        title: identity.title().map(bounded),
        class: identity.class().map(bounded),
        instance: identity.instance().map(bounded),
        sandbox_engine: identity.sandbox().engine().map(bounded),
        sandbox_app_id: identity.sandbox().app_id().map(bounded),
        dialog: identity.is_dialog(),
        transient: identity.is_transient(),
        at_startup: identity.is_at_startup(),
    }
}

fn corner_radius_snapshot(radius: sweets_config::CornerRadius) -> CornerRadiusSnapshot {
    let [top_left, top_right, bottom_right, bottom_left] = radius.corners();
    CornerRadiusSnapshot {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    }
}

pub(super) fn capabilities() -> Capabilities {
    Capabilities {
        compositor_version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol_version: PROTOCOL_VERSION,
        queries: [
            "version",
            "system_info",
            "outputs",
            "output",
            "workspaces",
            "workspace",
            "pointer",
            "keyboard",
            "batch",
            "replay_events",
            "special_workspace",
            "scratchpad",
            "scratchpads",
            "windows",
            "pick_window",
            "quit_close_windows",
            "layers",
            "captures",
            "window",
            "window_rule",
            "window_appearance",
            "window_icon",
            "input_activity",
            "inputs",
            "input",
            "frames",
            "frame",
            "config",
            "config_settings",
            "status",
            "xwayland",
            "binds",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        actions: [
            "close",
            "close_window",
            "force_close",
            "force_close_window",
            "focus",
            "focus_window",
            "focus_output",
            "focus_output_id",
            "set_keyboard_layout",
            "set_binding_mode",
            "reset_binding_mode",
            "set_overview",
            "move",
            "move_to_output",
            "move_to_output_keep_number",
            "move_window_to_output",
            "move_window_to_output_id",
            "switch_workspace",
            "cycle_workspace",
            "switch_to_previous_workspace",
            "move_to_workspace",
            "move_window_to_workspace",
            "toggle_special_workspace",
            "move_to_special_workspace",
            "scratchpad_show",
            "scratchpad_hide",
            "scratchpad_toggle",
            "scratchpad_release",
            "toggle_floating",
            "raise_floating",
            "lower_floating",
            "set_window_floating",
            "set_window_pinned",
            "set_window_urgent",
            "set_window_floating_geometry",
            "window_keep_awake",
            "set_window_minimized",
            "set_window_maximized",
            "set_window_fullscreen",
            "toggle_fullscreen",
            "toggle_windowed_fullscreen",
            "toggle_maximize",
            "minimize",
            "restore_minimized",
            "set_layout",
            "cycle_layout",
            "reset_layout",
            "cycle_master_position",
            "resize_focused",
            "reload",
            "set_gaming_mode",
            "toggle_gaming_mode",
            "set_debug_damage",
            "output_power",
            "output_transform",
            "quit",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        events: sweets_ipc::EventFilter::ALL
            .into_iter()
            .map(|filter| filter.as_str().to_owned())
            .collect(),
        streams: ["subscribe", "resume_events"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        max_request_bytes: sweets_ipc::MAX_REQUEST_BYTES as u32,
        max_response_bytes: sweets_ipc::MAX_RESPONSE_BYTES as u32,
        max_event_bytes: sweets_ipc::MAX_EVENT_BYTES as u32,
        max_subscriber_queue_bytes: sweets_ipc::MAX_SUBSCRIBER_QUEUE_BYTES as u32,
        max_replay_events: sweets_ipc::MAX_REPLAY_EVENTS as u16,
        max_replay_bytes: sweets_ipc::MAX_REPLAY_BYTES as u32,
        max_batch_items: sweets_ipc::MAX_BATCH_ITEMS as u16,
        max_batch_cost: sweets_ipc::MAX_BATCH_COST as u16,
        batch_workspace_cost: sweets_ipc::BATCH_WORKSPACE_COST as u16,
        batch_window_cost: sweets_ipc::BATCH_WINDOW_COST as u16,
        batch_output_cost: sweets_ipc::BATCH_OUTPUT_COST as u16,
        batch_input_cost: sweets_ipc::BATCH_INPUT_COST as u16,
        batch_frame_cost: sweets_ipc::BATCH_FRAME_COST as u16,
    }
}

fn validate_batch(batch: &BatchQuery) -> Result<(), IpcError> {
    if batch.items.is_empty() {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "batch query must contain at least one item",
        ));
    }
    if batch.items.len() > sweets_ipc::MAX_BATCH_ITEMS {
        return Err(IpcError::new(
            ErrorCode::LimitExceeded,
            "batch query contains too many items",
        ));
    }
    let cost = batch
        .items
        .iter()
        .try_fold(0_usize, |cost, item| cost.checked_add(item.cost()));
    if cost.is_none_or(|cost| cost > sweets_ipc::MAX_BATCH_COST) {
        return Err(IpcError::new(
            ErrorCode::LimitExceeded,
            "batch query exceeds the response cost budget",
        ));
    }
    Ok(())
}

fn workspace_snapshot(
    snapshot: crate::desktop::WorkspaceSnapshot,
) -> Result<WorkspaceSnapshot, IpcError> {
    bounded_count(
        snapshot.windows.len(),
        sweets_ipc::MAX_WINDOWS,
        "workspace windows",
    )?;
    Ok(WorkspaceSnapshot {
        id: WorkspaceId(snapshot.id.number()),
        output: snapshot.output_name.map(|name| OutputId(bounded(&name))),
        name: snapshot.name,
        active: snapshot.active,
        urgent: snapshot.urgent,
        layout: ipc_layout(snapshot.layout),
        open_as_floating: snapshot.open_as_floating,
        master_position: ipc_master_position(snapshot.master_position),
        windows: snapshot
            .windows
            .into_iter()
            .map(|view| WindowId(view.number()))
            .collect(),
    })
}

pub(super) fn window_group_snapshot(
    group: crate::desktop::GroupMembership,
) -> sweets_ipc::WindowGroupSnapshot {
    sweets_ipc::WindowGroupSnapshot {
        id: group.id.number(),
        index: group.index,
        shown: group.shown,
        locked: group.locked,
    }
}

fn window_snapshot(
    snapshot: crate::shell::ToplevelSnapshot,
    group: Option<crate::desktop::GroupMembership>,
    scrolling: Option<crate::desktop::ScrollingPosition>,
    toplevel_identifier: Option<&str>,
) -> WindowSnapshot {
    let (kind, pid) = match snapshot.kind {
        crate::shell::ViewKind::Xdg => (
            WindowKind::Xdg,
            crate::protocol::surface_client_pid(&snapshot.surface),
        ),
        crate::shell::ViewKind::X11 => (WindowKind::X11, None),
    };
    WindowSnapshot {
        id: WindowId(snapshot.id.number()),
        parent: snapshot.parent.map(|parent| WindowId(parent.number())),
        toplevel_identifier: toplevel_identifier.map(str::to_owned),
        kind,
        pid,
        title: snapshot.title.as_deref().map(bounded),
        app_id: snapshot.app_id.as_deref().map(bounded),
        class: snapshot.class.as_deref().map(bounded),
        instance: snapshot.instance.as_deref().map(bounded),
        sandbox_engine: snapshot.sandbox.engine().map(bounded),
        sandbox_app_id: snapshot.sandbox.app_id().map(bounded),
        workspace: super::ipc_workspace_location(
            snapshot.workspace,
            snapshot.special_name.as_ref(),
            snapshot.scratchpad_name.as_ref(),
        ),
        output: snapshot.output_name.map(|name| OutputId(bounded(&name))),
        active: snapshot.active,
        focus_recency: snapshot.focus_recency,
        floating: snapshot.floating,
        target_geometry: snapshot
            .target
            .map(|target| sweets_ipc::WindowGeometrySnapshot {
                position: target.location,
                size: target.size,
            }),
        scrolling: scrolling.map(Into::into),
        group: group.map(window_group_snapshot),
        pinned: snapshot.pinned,
        maximized: snapshot.maximized,
        minimized: snapshot.minimized,
        fullscreen: snapshot.fullscreen,
        windowed_fullscreen: snapshot.windowed_fullscreen,
        urgent: snapshot.urgent,
        unresponsive: snapshot.unresponsive,
        idle_inhibit: snapshot.idle_inhibit,
        keep_awake: snapshot.keep_awake,
        icon: snapshot.icon.as_ref().map(window_icon_snapshot),
    }
}

impl From<crate::desktop::ScrollingPosition> for sweets_ipc::WindowScrollingSnapshot {
    fn from(position: crate::desktop::ScrollingPosition) -> Self {
        Self {
            column: position.column,
            row: position.row,
        }
    }
}

pub(super) fn window_icon_snapshot(icon: &crate::shell::ViewIcon) -> WindowIconSnapshot {
    WindowIconSnapshot {
        name: icon.name().map(bounded),
        buffers: icon
            .buffers()
            .iter()
            .take(sweets_ipc::MAX_WINDOW_ICON_BUFFERS)
            .map(window_icon_buffer_snapshot)
            .collect(),
    }
}

fn window_icon_buffer_snapshot(buffer: &crate::shell::ViewIconBuffer) -> WindowIconBufferSnapshot {
    WindowIconBufferSnapshot {
        size: buffer.size(),
        scale: buffer.scale(),
        retained: matches!(buffer.pixels(), crate::shell::ViewIconPixels::Retained(_)),
    }
}

fn validate_window_icon_query(query: &WindowIconQuery) -> Result<(), IpcError> {
    if query.size.is_some_and(|size| size <= 0) || query.scale.is_some_and(|scale| scale <= 0) {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "icon size and scale must be positive",
        ));
    }
    Ok(())
}

fn select_window_icon_buffer<'a>(
    buffers: &'a [crate::shell::ViewIconBuffer],
    query: &WindowIconQuery,
) -> Result<&'a crate::shell::ViewIconBuffer, IpcError> {
    let matching = buffers
        .iter()
        .filter(|buffer| query.size.is_none_or(|size| buffer.size() == size))
        .filter(|buffer| query.scale.is_none_or(|scale| buffer.scale() == scale))
        .collect::<Vec<_>>();
    let missing = || IpcError::new(ErrorCode::NotFound, "window declared no such icon buffer");
    if query.size.is_some() {
        return match matching.as_slice() {
            [] => Err(missing()),
            [buffer] => Ok(buffer),
            _ => Err(IpcError::new(
                ErrorCode::Ambiguous,
                "icon size is ambiguous; provide a scale",
            )),
        };
    }
    matching
        .iter()
        .copied()
        .filter(|buffer| matches!(buffer.pixels(), crate::shell::ViewIconPixels::Retained(_)))
        .max_by_key(|buffer| (buffer.size(), buffer.scale()))
        .or_else(|| {
            matching
                .iter()
                .copied()
                .max_by_key(|buffer| (buffer.size(), buffer.scale()))
        })
        .ok_or_else(missing)
}

fn layer_snapshot(
    snapshot: crate::shell::LayerShellSnapshot,
    global_blur: sweets_config::BlurConfig,
) -> LayerSnapshot {
    let blur_policy = match snapshot.appearance.blur() {
        None => LayerBlurPolicy::Inherit,
        Some(true) => LayerBlurPolicy::Force,
        Some(false) => LayerBlurPolicy::Veto,
    };
    let blur_effect_requested = snapshot.mapped
        && snapshot.output.is_some()
        && snapshot.geometry.is_some()
        && global_blur.enabled()
        && blur_policy != LayerBlurPolicy::Veto
        && (snapshot.client_blur_requested || blur_policy == LayerBlurPolicy::Force);
    let blur_mode_overridden = snapshot.appearance.blur_mode().is_some();
    let blur_mode = snapshot
        .appearance
        .blur_mode()
        .unwrap_or_else(|| global_blur.mode());
    LayerSnapshot {
        id: LayerId(snapshot.id),
        namespace: bounded(&snapshot.namespace),
        layer: match snapshot.layer {
            sweets_config::LayerKind::Background => LayerKind::Background,
            sweets_config::LayerKind::Bottom => LayerKind::Bottom,
            sweets_config::LayerKind::Top => LayerKind::Top,
            sweets_config::LayerKind::Overlay => LayerKind::Overlay,
        },
        mapped: snapshot.mapped,
        requested_output: OutputId(bounded(&snapshot.requested_output)),
        explicit_output: snapshot.explicit_output,
        output: snapshot.output.as_deref().map(bounded).map(OutputId),
        geometry: snapshot.geometry.map(|geometry| LayerGeometrySnapshot {
            position: (geometry.loc.x, geometry.loc.y),
            size: (geometry.size.w, geometry.size.h),
        }),
        keyboard_interactivity: match snapshot.keyboard_interactivity {
            smithay::wayland::shell::wlr_layer::KeyboardInteractivity::None => {
                LayerKeyboardInteractivity::None
            }
            smithay::wayland::shell::wlr_layer::KeyboardInteractivity::Exclusive => {
                LayerKeyboardInteractivity::Exclusive
            }
            smithay::wayland::shell::wlr_layer::KeyboardInteractivity::OnDemand => {
                LayerKeyboardInteractivity::OnDemand
            }
        },
        appearance: LayerAppearanceSnapshot {
            // the configured focused opacity, which is what this field has
            // always meant: every configuration without a focus pair resolves
            // one value for both states
            opacity: snapshot.appearance.opacity().value(),
            blur_policy,
            blur_mode: match blur_mode {
                sweets_config::BlurMode::Optimized => LayerBlurMode::Optimized,
                sweets_config::BlurMode::Scene => LayerBlurMode::Scene,
            },
            blur_mode_overridden,
            blur_ignore_alpha: snapshot
                .appearance
                .blur_ignore_alpha()
                .map(|value| value.value()),
            global_blur_enabled: global_blur.enabled(),
            client_blur_requested: snapshot.client_blur_requested,
            blur_effect_requested,
        },
    }
}

fn ipc_layout(layout: sweets_config::LayoutKind) -> LayoutKind {
    match layout {
        sweets_config::LayoutKind::Tile => LayoutKind::Tile,
        sweets_config::LayoutKind::Monocle => LayoutKind::Monocle,
        sweets_config::LayoutKind::Centered => LayoutKind::Centered,
        sweets_config::LayoutKind::Grid => LayoutKind::Grid,
        sweets_config::LayoutKind::Columns => LayoutKind::Columns,
        sweets_config::LayoutKind::Deck => LayoutKind::Deck,
        sweets_config::LayoutKind::Dwindle => LayoutKind::Dwindle,
        sweets_config::LayoutKind::Scrolling => LayoutKind::Scrolling,
    }
}

fn ipc_master_position(position: crate::layout::MasterPosition) -> MasterPosition {
    match position {
        crate::layout::MasterPosition::Left => MasterPosition::Left,
        crate::layout::MasterPosition::Top => MasterPosition::Top,
        crate::layout::MasterPosition::Right => MasterPosition::Right,
        crate::layout::MasterPosition::Bottom => MasterPosition::Bottom,
    }
}

/// describes every rule that accepted `identity`, in declaration order
fn matched_rule_snapshots(
    rules: &[sweets_config::WindowRule],
    identity: &sweets_config::ViewIdentity,
) -> Vec<MatchedRuleSnapshot> {
    rules
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.matcher().matches(identity))
        .map(|(index, rule)| MatchedRuleSnapshot {
            index: index as u32,
            matcher: rule_matcher_snapshot(rule.matcher()),
        })
        .collect()
}

/// describes every rule an exclusion skipped, in declaration order
fn excluded_rule_snapshots(
    rules: &[sweets_config::WindowRule],
    identity: &sweets_config::ViewIdentity,
) -> Vec<ExcludedRuleSnapshot> {
    rules
        .iter()
        .enumerate()
        .filter_map(|(index, rule)| {
            let exclusion = rule.matcher().excluded_by(identity)?;
            Some(ExcludedRuleSnapshot {
                index: index as u32,
                exclusion: exclusion as u32,
                matcher: rule_matcher_snapshot(rule.matcher()),
            })
        })
        .collect()
}

fn rule_matcher_snapshot(matcher: &sweets_config::RuleMatcher) -> RuleMatcherSnapshot {
    RuleMatcherSnapshot {
        require: rule_predicates_snapshot(matcher.require()),
        exclude: matcher
            .exclude()
            .iter()
            .map(rule_predicates_snapshot)
            .collect(),
    }
}

fn rule_predicates_snapshot(predicates: &sweets_config::RulePredicates) -> RulePredicatesSnapshot {
    RulePredicatesSnapshot {
        backend: predicates.backend().map(|backend| match backend {
            sweets_config::ViewBackend::Xdg => RuleBackend::Xdg,
            sweets_config::ViewBackend::XWayland => RuleBackend::Xwayland,
        }),
        app_id: predicates.app_id().map(string_match_snapshot),
        instance: predicates.instance().map(string_match_snapshot),
        sandbox_engine: predicates.sandbox_engine().map(string_match_snapshot),
        sandbox_app_id: predicates.sandbox_app_id().map(string_match_snapshot),
        title: predicates.title().map(string_match_snapshot),
        dialog: predicates.dialog(),
        transient: predicates.transient(),
        at_startup: predicates.at_startup(),
    }
}

fn string_match_snapshot(matcher: &sweets_config::StringMatch) -> StringMatchSnapshot {
    StringMatchSnapshot {
        predicate: match matcher.predicate() {
            sweets_config::StringPredicate::Exact => RuleStringPredicate::Exact,
            sweets_config::StringPredicate::Prefix => RuleStringPredicate::Prefix,
            sweets_config::StringPredicate::Suffix => RuleStringPredicate::Suffix,
            sweets_config::StringPredicate::Contains => RuleStringPredicate::Contains,
        },
        pattern: bounded(matcher.pattern()),
        ignore_case: matcher.ignore_case(),
    }
}

fn opening_policy_snapshot(policy: &sweets_config::OpeningPolicy) -> OpeningPolicySnapshot {
    OpeningPolicySnapshot {
        workspace: policy.workspace().map(WorkspaceId),
        monitor: policy
            .monitors()
            .iter()
            .filter_map(|selector| match selector {
                sweets_config::MonitorSelector::Connector(name) => {
                    Some(RuleMonitorSelectorSnapshot::Connector {
                        connector: OutputId(bounded(name)),
                    })
                }
                sweets_config::MonitorSelector::Description(description) => {
                    Some(RuleMonitorSelectorSnapshot::Description {
                        make: description.make().map(bounded),
                        model: description.model().map(bounded),
                        serial: description.serial().map(bounded),
                    })
                }
                sweets_config::MonitorSelector::Fallback => None,
            })
            .collect(),
        floating: policy.floating(),
        group: policy.group().map(|group| match group {
            sweets_config::WindowGroupRule::Never => sweets_ipc::RuleGroupPolicy::Never,
            sweets_config::WindowGroupRule::Join => sweets_ipc::RuleGroupPolicy::Join,
            sweets_config::WindowGroupRule::New => sweets_ipc::RuleGroupPolicy::New,
        }),
        focus: policy.focus(),
        decorations: policy.decorations().map(|preference| match preference {
            sweets_config::DecorationPreference::Server => {
                sweets_ipc::RuleDecorationPreference::Server
            }
            sweets_config::DecorationPreference::Client => {
                sweets_ipc::RuleDecorationPreference::Client
            }
        }),
        size: policy.size().map(|size| RuleSizeSnapshot {
            width: rule_length_snapshot(size.width()),
            height: rule_length_snapshot(size.height()),
        }),
        position: policy.position().map(rule_position_snapshot),
        maximized: policy.maximized(),
        fullscreen: policy.fullscreen(),
        adaptive_sync: policy.adaptive_sync(),
        stacking: policy.stacking().map(|stacking| match stacking {
            sweets_config::WindowStacking::Normal => RuleStacking::Normal,
            sweets_config::WindowStacking::Above => RuleStacking::Above,
            sweets_config::WindowStacking::Below => RuleStacking::Below,
        }),
        corner_radius: policy.corner_radius().map(corner_radius_snapshot),
        keep_aspect_ratio: policy.keep_aspect_ratio(),
        remember_geometry: policy.remember_geometry(),
        close_protection_ms: policy.close_protection_ms(),
    }
}

fn rule_length_snapshot(length: sweets_config::RuleLength) -> RuleLengthSnapshot {
    RuleLengthSnapshot {
        value: length.value(),
        unit: if length.is_fraction() {
            RuleLengthUnit::Fraction
        } else {
            RuleLengthUnit::LogicalPixels
        },
    }
}

fn rule_anchor_snapshot(anchor: sweets_config::WindowAnchor) -> RuleAnchor {
    match anchor {
        sweets_config::WindowAnchor::Center => RuleAnchor::Center,
        sweets_config::WindowAnchor::TopLeft => RuleAnchor::TopLeft,
        sweets_config::WindowAnchor::Top => RuleAnchor::Top,
        sweets_config::WindowAnchor::TopRight => RuleAnchor::TopRight,
        sweets_config::WindowAnchor::Left => RuleAnchor::Left,
        sweets_config::WindowAnchor::Right => RuleAnchor::Right,
        sweets_config::WindowAnchor::BottomLeft => RuleAnchor::BottomLeft,
        sweets_config::WindowAnchor::Bottom => RuleAnchor::Bottom,
        sweets_config::WindowAnchor::BottomRight => RuleAnchor::BottomRight,
    }
}

fn rule_position_snapshot(position: sweets_config::RulePosition) -> RulePositionSnapshot {
    match position {
        sweets_config::RulePosition::Anchor(anchor) => {
            RulePositionSnapshot::Anchor(rule_anchor_snapshot(anchor))
        }
        sweets_config::RulePosition::Coordinates(x, y) => RulePositionSnapshot::Coordinates {
            x: rule_length_snapshot(x),
            y: rule_length_snapshot(y),
        },
        sweets_config::RulePosition::AnchoredOffset(anchor, x, y) => {
            RulePositionSnapshot::AnchoredOffset {
                anchor: rule_anchor_snapshot(anchor),
                x: rule_length_snapshot(x),
                y: rule_length_snapshot(y),
            }
        }
        sweets_config::RulePosition::Pointer => RulePositionSnapshot::Pointer,
    }
}

fn output_snapshot(snapshot: &OutputHeadSnapshot) -> OutputSnapshot {
    let (modes, _) = crate::backend::listed_modes(
        &snapshot.modes,
        snapshot.current_mode,
        sweets_ipc::MAX_MODES_PER_OUTPUT,
    );
    OutputSnapshot {
        id: OutputId(bounded(&snapshot.name)),
        description: bounded(&snapshot.description),
        make: bounded(&snapshot.make),
        model: bounded(&snapshot.model),
        serial_number: bounded(&snapshot.serial_number),
        physical_size_mm: snapshot.physical_size_mm,
        modes: modes.into_iter().map(mode_snapshot).collect(),
        enabled: snapshot.enabled,
        powered: snapshot.powered,
        current_mode: mode_snapshot(snapshot.current_mode),
        position: snapshot.position,
        scale: snapshot.scale.as_f64(),
        transform: transform(snapshot.transform),
        adaptive_sync_supported: snapshot.adaptive_sync_supported,
        adaptive_sync_mode: adaptive_sync_mode(snapshot.adaptive_sync_mode),
        adaptive_sync: snapshot.adaptive_sync,
        allow_tearing: snapshot.allow_tearing,
        tearing_capability: snapshot.tearing_capability,
        gamma_supported: snapshot.gamma_size.is_some(),
        hdr_supported: snapshot.hdr_supported,
        hdr: snapshot.hdr,
        sdr_brightness: snapshot.hdr.then(|| snapshot.sdr_brightness.nits()),
        scanout_format: snapshot.scanout_format.map(format_name),
    }
}

/// the readable name of the formats Sweets scans out, the four-character code otherwise
pub(super) fn format_name(format: smithay::backend::allocator::Fourcc) -> String {
    use smithay::backend::allocator::Fourcc;
    match format {
        Fourcc::Argb8888 => "ARGB8888".to_owned(),
        Fourcc::Xrgb8888 => "XRGB8888".to_owned(),
        Fourcc::Abgr8888 => "ABGR8888".to_owned(),
        Fourcc::Xbgr8888 => "XBGR8888".to_owned(),
        Fourcc::Argb2101010 => "ARGB2101010".to_owned(),
        Fourcc::Xrgb2101010 => "XRGB2101010".to_owned(),
        Fourcc::Abgr2101010 => "ABGR2101010".to_owned(),
        Fourcc::Xbgr2101010 => "XBGR2101010".to_owned(),
        format => format.to_string(),
    }
}

pub(super) fn mode_snapshot(mode: crate::backend::AdvertisedMode) -> ModeSnapshot {
    ModeSnapshot {
        size: mode.size,
        refresh_millihertz: mode.refresh_millihertz,
        preferred: mode.preferred,
    }
}

pub(super) fn adaptive_sync_mode(
    value: sweets_config::AdaptiveSyncMode,
) -> sweets_ipc::AdaptiveSyncMode {
    match value {
        sweets_config::AdaptiveSyncMode::Disabled => sweets_ipc::AdaptiveSyncMode::Disabled,
        sweets_config::AdaptiveSyncMode::Always => sweets_ipc::AdaptiveSyncMode::Always,
        sweets_config::AdaptiveSyncMode::OnDemand => sweets_ipc::AdaptiveSyncMode::OnDemand,
    }
}

pub(super) fn transform(value: sweets_config::MonitorTransform) -> Transform {
    match value {
        sweets_config::MonitorTransform::Normal => Transform::Normal,
        sweets_config::MonitorTransform::Rotate90 => Transform::Rotate90,
        sweets_config::MonitorTransform::Rotate180 => Transform::Rotate180,
        sweets_config::MonitorTransform::Rotate270 => Transform::Rotate270,
        sweets_config::MonitorTransform::Flipped => Transform::Flipped,
        sweets_config::MonitorTransform::Flipped90 => Transform::Flipped90,
        sweets_config::MonitorTransform::Flipped180 => Transform::Flipped180,
        sweets_config::MonitorTransform::Flipped270 => Transform::Flipped270,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweets_ipc::{
        BatchQuery, BatchQueryItem, ErrorCode, InputId, LayerBlurMode, LayerBlurPolicy, LayerKind,
        OutputId, WindowIconQuery, WindowId, WorkspaceId, WorkspaceSelector,
    };

    use crate::shell::{ViewIconBuffer, ViewIconPixels};

    use super::{
        capabilities, layer_snapshot, opening_policy_snapshot, select_window_icon_buffer,
        validate_batch,
    };

    /// every name a wire enum accepts, as serde lists them when it refuses an unknown one
    fn accepted<T: serde::de::DeserializeOwned>() -> Vec<String> {
        let error = serde_json::from_str::<T>("\"no_such_name\"")
            .err()
            .expect("an invented name is refused")
            .to_string();
        let names = error.split('`').skip(3).step_by(2);
        names.map(str::to_owned).collect()
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    #[test]
    fn version_lists_every_action_and_query_the_wire_accepts() {
        let listed = capabilities();
        assert_eq!(
            sorted(listed.actions),
            sorted(accepted::<sweets_ipc::Action>())
        );

        // actions have their own list, so `action` itself is in none
        let mut requests = listed.queries;
        requests.extend(listed.streams);
        requests.push("action".to_owned());
        assert_eq!(
            sorted(requests),
            sorted(accepted::<sweets_ipc::RequestKind>())
        );
    }

    #[test]
    fn layer_snapshot_explains_resolved_rule_and_blur_gate() {
        let config = sweets_config::load_source(
            Path::new("/test/layer-ipc.lua"),
            br#"
                sweets.blur({ enabled = false, mode = "optimized" })
                sweets.layer_rule({
                    namespace = "waybar",
                    layer = "bottom",
                    opacity = 0.92,
                    blur = true,
                    blur_mode = "scene",
                    blur_ignore_alpha = 0.35,
                })
            "#,
        )
        .unwrap_or_else(|error| panic!("layer configuration should load: {error}"));
        let appearance = config.resolve_layer_appearance(&sweets_config::LayerIdentity::new(
            "waybar".to_owned(),
            sweets_config::LayerKind::Bottom,
        ));
        let snapshot = layer_snapshot(
            crate::shell::LayerShellSnapshot {
                id: 3,
                namespace: "waybar".to_owned(),
                layer: sweets_config::LayerKind::Bottom,
                mapped: true,
                requested_output: "DP-2".to_owned(),
                explicit_output: false,
                output: Some("DP-2".to_owned()),
                geometry: Some(smithay::utils::Rectangle::new(
                    (0, 0).into(),
                    (2560, 34).into(),
                )),
                keyboard_interactivity:
                    smithay::wayland::shell::wlr_layer::KeyboardInteractivity::None,
                appearance,
                client_blur_requested: false,
            },
            config.blur(),
        );

        assert_eq!(snapshot.layer, LayerKind::Bottom);
        assert_eq!(
            snapshot.geometry.map(|geometry| geometry.size),
            Some((2560, 34))
        );
        assert_eq!(snapshot.appearance.opacity, 0.92);
        assert_eq!(snapshot.appearance.blur_policy, LayerBlurPolicy::Force);
        assert_eq!(snapshot.appearance.blur_mode, LayerBlurMode::Scene);
        assert!(snapshot.appearance.blur_mode_overridden);
        assert_eq!(snapshot.appearance.blur_ignore_alpha, Some(0.35));
        assert!(!snapshot.appearance.global_blur_enabled);
        assert!(!snapshot.appearance.blur_effect_requested);
    }

    #[test]
    fn connector_rule_diagnostic_reports_the_requested_selector() {
        let config = sweets_config::load_source(
            Path::new("/test/rule-monitor-ipc.lua"),
            br#"sweets.window_rule({ app_id = "app", monitor = "DP-1" })"#,
        )
        .expect("connector rule loads");
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some("app".to_owned()),
                None,
                false,
                false,
            ))
            .expect("rule resolves");
        assert_eq!(
            opening_policy_snapshot(&policy).monitor,
            vec![sweets_ipc::RuleMonitorSelectorSnapshot::Connector {
                connector: sweets_ipc::OutputId("DP-1".to_owned()),
            }]
        );
    }

    #[test]
    fn monitor_rule_diagnostic_retains_the_unresolved_list_in_order() {
        let config = sweets_config::load_source(
            Path::new("/test/rule-monitor-description-ipc.lua"),
            br#"sweets.window_rule({ app_id = "app", monitor = { "DP-2", { make = "DEL", serial = "B" } } })"#,
        )
        .expect("description rule loads");
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some("app".to_owned()),
                None,
                false,
                false,
            ))
            .expect("rule resolves");
        assert_eq!(
            opening_policy_snapshot(&policy).monitor,
            vec![
                sweets_ipc::RuleMonitorSelectorSnapshot::Connector {
                    connector: sweets_ipc::OutputId("DP-2".to_owned()),
                },
                sweets_ipc::RuleMonitorSelectorSnapshot::Description {
                    make: Some("DEL".to_owned()),
                    model: None,
                    serial: Some("B".to_owned()),
                },
            ]
        );
    }

    #[test]
    fn rule_snapshot_reports_the_resolved_corner_radius() {
        let config = sweets_config::load_source(
            Path::new("/test/rule-ipc.lua"),
            br#"
                sweets.window_rule({
                    app_id = "app",
                    corner_radius = {
                        top_left = 1,
                        top_right = 2,
                        bottom_right = 3,
                        bottom_left = 4,
                    },
                })
            "#,
        )
        .unwrap_or_else(|error| panic!("rule configuration should load: {error}"));
        let policy = config
            .resolve_opening_policy(&sweets_config::ViewIdentity::xdg(
                Some("app".to_owned()),
                None,
                false,
                false,
            ))
            .unwrap_or_else(|error| panic!("rule should resolve: {error}"));

        assert_eq!(
            opening_policy_snapshot(&policy)
                .corner_radius
                .map(|radius| [
                    radius.top_left,
                    radius.top_right,
                    radius.bottom_right,
                    radius.bottom_left,
                ]),
            Some([1, 2, 3, 4])
        );
    }

    #[test]
    fn batch_validation_bounds_item_count_and_weighted_response_cost() {
        let capabilities = capabilities();
        assert!(capabilities.queries.iter().any(|query| query == "batch"));
        assert!(capabilities.queries.iter().any(|query| query == "layers"));
        assert!(
            capabilities
                .queries
                .iter()
                .any(|query| query == "replay_events")
        );
        assert_eq!(capabilities.streams, ["subscribe", "resume_events"]);
        assert_eq!(
            capabilities.max_replay_events,
            sweets_ipc::MAX_REPLAY_EVENTS as u16
        );
        assert_eq!(
            capabilities.max_replay_bytes,
            sweets_ipc::MAX_REPLAY_BYTES as u32
        );
        assert_eq!(
            capabilities.max_batch_items,
            sweets_ipc::MAX_BATCH_ITEMS as u16
        );
        assert_eq!(
            capabilities.batch_output_cost,
            sweets_ipc::BATCH_OUTPUT_COST as u16
        );
        assert_eq!(
            capabilities.batch_input_cost,
            sweets_ipc::BATCH_INPUT_COST as u16
        );
        assert_eq!(
            capabilities.batch_frame_cost,
            sweets_ipc::BATCH_FRAME_COST as u16
        );

        let empty =
            validate_batch(&BatchQuery { items: Vec::new() }).expect_err("empty batches must fail");
        assert_eq!(empty.code, ErrorCode::InvalidRequest);

        let too_many = BatchQuery {
            items: (0..=sweets_ipc::MAX_BATCH_ITEMS)
                .map(|_| {
                    BatchQueryItem::Workspace(WorkspaceSelector {
                        number: WorkspaceId(1),
                        output: None,
                    })
                })
                .collect(),
        };
        let error = validate_batch(&too_many).expect_err("item-count overflow must fail");
        assert_eq!(error.code, ErrorCode::LimitExceeded);

        let budgeted_outputs = BatchQuery {
            items: (0..(sweets_ipc::MAX_BATCH_COST / sweets_ipc::BATCH_OUTPUT_COST))
                .map(|index| BatchQueryItem::Output(OutputId(format!("DP-{index}"))))
                .collect(),
        };
        validate_batch(&budgeted_outputs).expect("the exact response budget must be accepted");

        let budgeted_inputs = BatchQuery {
            items: (0..(sweets_ipc::MAX_BATCH_COST / sweets_ipc::BATCH_INPUT_COST))
                .map(|index| BatchQueryItem::Input(InputId(format!("event{index}"))))
                .collect(),
        };
        validate_batch(&budgeted_inputs).expect("two input snapshots must fit the budget");

        let over_budget_inputs = BatchQuery {
            items: (0..=(sweets_ipc::MAX_BATCH_COST / sweets_ipc::BATCH_INPUT_COST))
                .map(|index| BatchQueryItem::Input(InputId(format!("event{index}"))))
                .collect(),
        };
        let error =
            validate_batch(&over_budget_inputs).expect_err("three input snapshots must fail");
        assert_eq!(error.code, ErrorCode::LimitExceeded);

        let budgeted_frames = BatchQuery {
            items: (0..sweets_ipc::MAX_BATCH_ITEMS)
                .map(|index| BatchQueryItem::Frame(OutputId(format!("DP-{index}"))))
                .collect(),
        };
        validate_batch(&budgeted_frames).expect("32 frame snapshots must fit the budget");

        let over_budget = BatchQuery {
            items: (0..=(sweets_ipc::MAX_BATCH_COST / sweets_ipc::BATCH_WINDOW_COST))
                .map(|index| BatchQueryItem::Window(WindowId(index as u64 + 1)))
                .collect(),
        };
        let error = validate_batch(&over_budget).expect_err("response-cost overflow must fail");
        assert_eq!(error.code, ErrorCode::LimitExceeded);
    }

    #[test]
    fn icon_selection_prefers_retained_pixels_and_explains_every_refusal() {
        let buffers = [
            ViewIconBuffer::for_test(32, 1, ViewIconPixels::Retained([0; 4].into())),
            ViewIconBuffer::for_test(32, 2, ViewIconPixels::Unsupported),
            ViewIconBuffer::for_test(256, 1, ViewIconPixels::TooLarge),
        ];
        let query = |size, scale| WindowIconQuery {
            window: WindowId(1),
            size,
            scale,
        };

        // the default request skips the larger undeliverable buffer
        let selected = select_window_icon_buffer(&buffers, &query(None, None))
            .unwrap_or_else(|error| panic!("a retained buffer must be selected: {error:?}"));
        assert_eq!((selected.size(), selected.scale()), (32, 1));

        // a named size keeps an undeliverable buffer visible so the caller
        // learns why, and resolves an ambiguous size only with a scale
        let selected = select_window_icon_buffer(&buffers, &query(Some(256), None))
            .unwrap_or_else(|error| panic!("a declared buffer must be selected: {error:?}"));
        assert!(matches!(selected.pixels(), ViewIconPixels::TooLarge));
        assert_eq!(
            select_window_icon_buffer(&buffers, &query(Some(32), None))
                .expect_err("two scales at one size are ambiguous")
                .code,
            ErrorCode::Ambiguous
        );
        let selected = select_window_icon_buffer(&buffers, &query(Some(32), Some(2)))
            .unwrap_or_else(|error| panic!("an exact selector must resolve: {error:?}"));
        assert!(matches!(selected.pixels(), ViewIconPixels::Unsupported));
        assert_eq!(
            select_window_icon_buffer(&buffers, &query(Some(48), None))
                .expect_err("an undeclared size is absent")
                .code,
            ErrorCode::NotFound
        );
    }
}
