mod bindings;
mod capture;
mod config;
mod dnd;
mod frame;
mod gaming;
mod hot_corner;
mod ipc;
mod lid;
pub(crate) mod listener;
mod native;
mod native_recovery;
mod outputs;
#[cfg(target_os = "linux")]
mod power_key;
mod readback;
mod remembered_geometry;
mod render_deadline;
mod scratchpad;
mod shutdown;
mod signals;
mod snapshot;
mod socket;
mod startup;
mod terminal;
pub(crate) mod xwayland;

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    ffi::OsString,
    fmt,
    time::Instant,
};

use calloop::{
    EventLoop, RegistrationToken,
    timer::{TimeoutAction, Timer},
};
use smithay::{backend::winit::WinitEvent, reexports::wayland_server::Display};
use tracing::{debug, error, info, trace, warn};

use self::signals::Signal;

use crate::{
    backend::Backend,
    capture::CaptureEngine,
    config::{ActiveConfig, ConfigWatcher, ReloadWorker},
    cursor::{CursorTimerUpdate, CursorWorker},
    input::{self, CursorInactivityTimerUpdate},
    ipc::IpcServer,
    notify::{NotifyLoader, NotifyRequest, NotifyWorker},
    protocol::IdleTimerUpdate,
    protocol::RenderUnfocusedTimerUpdate,
    session::{ProcessLauncher, SessionManager},
};

pub(crate) use crate::protocol::State;

pub fn run(
    config: crate::config::StartupConfig,
    backend: crate::backend::BackendMode,
    socket_name: Option<&str>,
) -> Result<(), RuntimeError> {
    let runtime = Runtime::new(&config, backend, socket_name)?;
    // a reload replaces everything in here, so do not keep it for the whole session
    drop(config);
    runtime.run()
}

struct Runtime {
    // shutdown takes these owners together before invoking any destructor
    state: Option<State>,
    display: Option<Display<State>>,
    event_loop: Option<EventLoop<'static, State>>,
    wayland_socket_token: Option<RegistrationToken>,
    socket_name: OsString,
}

impl Runtime {
    fn run(mut self) -> Result<(), RuntimeError> {
        let state = self.state.as_ref().expect("runtime state is present");
        info!(
            socket = %self.socket_name.to_string_lossy(),
            backend = state.backend.name(),
            "Wayland socket ready"
        );
        {
            let state = self.state.as_mut().expect("runtime state is present");
            let runtime = &mut **state;
            runtime.session.start(&mut runtime.processes);
        }
        info!("starting Wayland event loop");

        let event_loop_result = (|| {
            loop {
                let state = self.state.as_mut().expect("runtime state is present");
                if state.shutdown_requested || state.fatal_error.is_some() {
                    break;
                }
                let timeout =
                    std::mem::take(&mut state.timing_recheck).then_some(std::time::Duration::ZERO);
                self.event_loop
                    .as_mut()
                    .expect("runtime event loop is present")
                    .dispatch(
                        timeout,
                        self.state.as_mut().expect("runtime state is present"),
                    )
                    .context("dispatching the event loop")?;
                let loop_handle = self
                    .event_loop
                    .as_ref()
                    .expect("runtime event loop is present")
                    .handle();
                let state = self.state.as_mut().expect("runtime state is present");
                for trigger in state.backend.finish_switch_initialization() {
                    state.run_switch_bindings(trigger);
                }
                state.refresh_panel_policy();
                state.process_pending_actions();
                state.process_pending_config_result();
                state.persist_remembered_geometry();
                state.dispatch_and_flush(
                    &loop_handle,
                    self.display.as_mut().expect("runtime display is present"),
                )?;
            }
            Ok(())
        })();

        let loop_handle = self
            .event_loop
            .as_ref()
            .expect("runtime event loop is present")
            .handle();
        if let Some(token) = self.wayland_socket_token.take() {
            loop_handle.remove(token);
        }
        let state = self.state.as_mut().expect("runtime state is present");
        // outputs still exist here, so open windows resolve their monitor
        state.remember_open_geometry();
        state.cancel_ipc_pick();
        state.service_ipc_pick(false, &loop_handle);
        let clean_exit = event_loop_result.is_ok() && state.fatal_error.is_none();
        state.finish_quit_before_shutdown(&loop_handle, clean_exit);
        state.ipc.shutdown(&loop_handle);
        state.release_all_timing();
        state.shutdown_input_method();
        state.cancel_active_grabs();
        {
            let runtime = &mut **state;
            let deadline = runtime.session.begin_stop(&mut runtime.processes);
            let display = self.display.as_mut().expect("runtime display is present");
            while state.processes.portable_startups_running() && Instant::now() < deadline {
                let _ = display.dispatch_clients(state);
                let _ = display.flush_clients();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let runtime = &mut **state;
            runtime.session.finish_stop(&mut runtime.processes);
        }
        state.stop_xwm();
        {
            // this handle must drop before the later protocol/import teardown
            let display_handle = state.display_handle.clone();
            state.xwayland.stop(&loop_handle, &display_handle);
        }
        let _ = state.processes.reap_finished();
        info!("stopping Wayland event loop");
        let result = event_loop_result.and_then(|()| match state.fatal_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        });
        drop(loop_handle);
        self.teardown_late_runtime();
        result
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.teardown_late_runtime();
    }
}

pub(crate) struct RuntimeData {
    system_info: sweets_ipc::SystemInfoSnapshot,
    // native backend devices are released explicitly before protocol state.
    backend: Backend,
    // keep submitted capture jobs after the backend so Rust's declaration-order
    // field drop releases the renderer before any timed-out client buffer.
    capture_fences: capture::CaptureFenceJobs,
    capture_readbacks: readback::CaptureReadbacks,
    snapshot_fences: Vec<snapshot::SnapshotFenceJob>,
    capture_engine: CaptureEngine,
    _cursor_worker: CursorWorker,
    _notify_worker: NotifyWorker,
    notify_loader: NotifyLoader,
    processes: ProcessLauncher,
    terminal_worker: crate::session::terminal::TerminalWorker,
    pending_terminal: Option<terminal::PendingTerminal>,
    session: SessionManager,
    xwayland: xwayland::XWaylandRuntime,
    pub(crate) active_config: ActiveConfig,
    gaming_mode: bool,
    debug_damage: bool,
    config_watcher: ConfigWatcher,
    config_reloader: ReloadWorker,
    geometry_writer: Option<crate::shell::remembered_geometry::GeometryWriter>,
    pending_config_result: Option<crate::config::ReloadResult>,
    pending_actions: VecDeque<QueuedAction>,
    pub(crate) ipc: IpcServer,
    idle_timer: Option<RegistrationToken>,
    cursor_timer: Option<RegistrationToken>,
    cursor_inactivity_timer: Option<RegistrationToken>,
    binding_repeat_timer: Option<RegistrationToken>,
    binding_hold_timer: Option<RegistrationToken>,
    hot_corner_timer: Option<(RegistrationToken, Instant)>,
    dnd_overview_timer: Option<(RegistrationToken, (smithay::utils::Serial, u64))>,
    render_unfocused_timer: Option<RegistrationToken>,
    resize_transaction_timer: Option<RegistrationToken>,
    frame_timers: HashMap<String, RegistrationToken>,
    render_timers: HashMap<String, RegistrationToken>,
    commit_timing_timer: Option<(RegistrationToken, std::time::Duration)>,
    session_timer: Option<RegistrationToken>,
    scratchpad_timer: Option<(RegistrationToken, Instant)>,
    native_recovery: native_recovery::NativeRecovery,
    native_queue_retry_timer: Option<(RegistrationToken, Instant)>,
    native_sources: Option<native::NativeSourceTokens>,
    pub(crate) shutdown_requested: bool,
    fatal_error: Option<RuntimeError>,
}

impl RuntimeData {
    fn shutdown_background_workers(&mut self) {
        // tell all of them first, so that one stuck worker does not use up the others' time
        let workers = [
            self.geometry_writer
                .as_mut()
                .and_then(|writer| writer.stop()),
            self.terminal_worker.stop(),
            self.config_watcher.stop(),
            self.config_reloader.stop(),
            self._cursor_worker.stop(),
            self._notify_worker.stop(),
        ];
        crate::worker::join_all(workers, crate::worker::STOP_LIMIT);
    }
}

impl State {
    pub(crate) fn workspace_action_policy(
        &self,
    ) -> (
        sweets_config::WorkspaceMode,
        sweets_config::WorkspaceShownElsewhere,
    ) {
        let general = self.active_config.current().general();
        (
            general.workspace_mode(),
            general.workspace_shown_elsewhere(),
        )
    }

    pub(crate) fn restart_failed_locker(&mut self) {
        let Some(command) = self
            .active_config
            .current()
            .general()
            .lock_restart()
            .cloned()
        else {
            return;
        };
        let Some(attempt) = self.take_lock_restart_attempt() else {
            return;
        };
        info!(
            attempt,
            command = command.program(),
            "restarting failed screen locker"
        );
        let _ = self.processes.launch_lock_restart(&command);
    }

    fn handle_session_timer(&mut self, now: Instant) -> TimeoutAction {
        let runtime = &mut **self;
        match runtime.session.handle_timeout(now, &mut runtime.processes) {
            Some(deadline) => TimeoutAction::ToInstant(deadline),
            None => {
                self.session_timer = None;
                TimeoutAction::Drop
            }
        }
    }

    fn ensure_session_timer(&mut self, handle: &calloop::LoopHandle<'static, State>) {
        if self.session_timer.is_some() {
            return;
        }
        match handle.insert_source(Timer::immediate(), |now, _, state| {
            state.handle_session_timer(now)
        }) {
            Ok(token) => self.session_timer = Some(token),
            Err(error) => warn!(%error, "could not register session helper deadline"),
        }
    }

    fn handle_signal(&mut self, signal: Signal) {
        // only watched while the test lid is injected, which a real session
        // never is
        if signal == Signal::SIGUSR1 || signal == Signal::SIGUSR2 {
            self.set_test_lid_closed(signal == Signal::SIGUSR1);
            return;
        }
        if signal == Signal::SIGCHLD {
            let exits = self.processes.reap_finished();
            for exit in exits {
                if exit.tag == crate::session::ProcessTag::LockRestart {
                    if self.lock_notice_is_abandoned() {
                        self.arm_lock_restart_retry();
                    }
                } else {
                    let runtime = &mut **self;
                    runtime.session.handle_exit(exit, &mut runtime.processes);
                }
            }
            return;
        }

        if !self.shutdown_requested {
            self.shutdown_requested = true;
            info!(signal = ?signal, "received shutdown signal");
        }
    }

    fn handle_winit_event(&mut self, event: WinitEvent) {
        match event {
            WinitEvent::Resized { size, .. } if size.w > 0 && size.h > 0 => {
                let Some(backend) = self.backend.nested_mut() else {
                    error!("received a nested event while the native backend is active");
                    return;
                };
                backend.resize(size);
                let logical_size = backend.logical_size();
                let dma_configs = backend
                    .capture_dma_config()
                    .map(|config| vec![(backend.output().name(), config)])
                    .unwrap_or_default();
                backend.request_redraw();
                self.resize_output(logical_size);
                self.update_capture_dma_configs(dma_configs);
                self.sync_output_administration();
                self.capture_engine.invalidate();
                debug!(
                    physical_size = ?size,
                    ?logical_size,
                    "resized nested output"
                );
            }
            WinitEvent::Input(event) => {
                let Some(backend) = self.backend.nested_mut() else {
                    error!("received a nested event while the native backend is active");
                    return;
                };
                let transform = backend.configured_transform();
                if let Some(action) = input::handle_nested_event(self, event, transform) {
                    self.queue_action(action);
                }
            }
            WinitEvent::Focus(false) => input::finish_paired_keys(self, None),
            WinitEvent::Resized { .. } | WinitEvent::Focus(true) => {}
            WinitEvent::Redraw => {
                if let Err(error) = self.render_nested_output() {
                    error!(%error, "nested output rendering failed");
                    self.fatal_error = Some(error);
                }
            }
            WinitEvent::CloseRequested => {
                info!("nested window requested shutdown");
                self.shutdown_requested = true;
            }
        }
    }

    fn process_pending_actions(&mut self) {
        while let Some(queued) = self.pending_actions.pop_front() {
            if matches!(&queued.paired, Some(input::PairedDispatch::Release(press))
                if !press.get() || self.shutdown_requested)
            {
                debug!(
                    action = queued.action.log_name(),
                    "declined paired release without a dispatched press or during shutdown"
                );
                continue;
            }
            if self.is_session_locked() {
                if queued.lock_authority == input::LockAuthority::Deny {
                    debug!(
                        action = queued.action.log_name(),
                        "suppressed compositor action while the session is locked"
                    );
                    continue;
                }
                // widening the lock boundary is worth a durable record.
                info!(
                    action = queued.action.log_name(),
                    "ran an authorized compositor action while the session is locked"
                );
            }
            if let Some(input::PairedDispatch::Press(press)) = queued.paired {
                press.set(true);
            }
            match queued.action {
                input::Action::Noop => {}
                input::Action::HideCursor => self.hide_cursor(),
                input::Action::ShowCursor => self.show_cursor(),
                input::Action::ChangeVt(vt) => {
                    if self.backend.native_mut().is_none() {
                        debug!(
                            vt = vt.number(),
                            "ignoring VT switch outside the native backend"
                        );
                        continue;
                    }
                    // retire protocol owners and queued requests before the
                    // backend restores hardware gamma and hands DRM away.
                    self.suspend_gamma_controls();
                    let result = self
                        .backend
                        .native_mut()
                        .expect("native backend presence was checked")
                        .change_vt(vt.number());
                    match result {
                        Ok(()) => {
                            input::finish_paired_keys(self, None);
                            self.input_state().clear_suppressed_input();
                            info!(vt = vt.number(), "requested native VT switch");
                        }
                        Err(error) => {
                            warn!(
                                vt = vt.number(),
                                %error,
                                "failed to request native VT switch"
                            );
                            // the seat is still active. Republish availability
                            // so failed owners may obtain fresh controls.
                            self.sync_output_administration();
                        }
                    }
                }
                input::Action::LaunchTerminal => self.request_terminal(queued.requested_at),
                input::Action::Spawn(command) => {
                    let token = self.mint_spawn_token(command.opening());
                    let launched = self.processes.launch(
                        &command,
                        token.as_ref().map(|token| token.as_str()),
                        queued.requested_at.elapsed(),
                    );
                    if !launched && let Some(token) = token {
                        self.cancel_spawn_token(&token);
                    }
                }
                input::Action::Close => {
                    self.close_focused_window();
                }
                input::Action::CloseRecentSelection => self.close_recent_selection(),
                input::Action::ForceClose => {
                    self.force_close_focused_window();
                }
                input::Action::FocusCycle(direction) => {
                    self.cycle_focus(direction);
                }
                input::Action::FocusLast(selection) => self.focus_last(selection),
                input::Action::FocusWindowMode(mode) => self.focus_window_mode(mode),
                input::Action::RecentWindows(direction, selection) => {
                    self.advance_recent_windows(direction, selection);
                }
                input::Action::CommitRecentWindows => self.commit_recent_windows(),
                input::Action::CancelRecentWindows => {
                    self.cancel_recent_windows(crate::switcher::SwitcherCancel::User);
                }
                input::Action::FocusWindow { matcher, spawn } => {
                    if !self.focus_matching_window(matcher) {
                        if let Some(command) = spawn {
                            let token = self.mint_spawn_token(None);
                            self.processes.launch(
                                &command,
                                token.as_ref().map(|token| token.as_str()),
                                queued.requested_at.elapsed(),
                            );
                        } else {
                            debug!("focus_window refused: no matching window and no spawn");
                        }
                    }
                }
                input::Action::FocusUrgent(fallback) => self.focus_urgent(fallback),
                input::Action::SwapWithMaster => {
                    self.swap_with_master();
                }
                input::Action::RotateStack(direction) => {
                    self.rotate_stack(direction);
                }
                input::Action::MoveCycle(direction) => {
                    self.move_cycled_tile(direction);
                }
                input::Action::FocusMaster => {
                    self.focus_master();
                }
                input::Action::SetFloatingGeometry(preset) => {
                    self.set_focused_floating_geometry(&preset);
                }
                input::Action::CenterWindow => {
                    self.center_windows(crate::desktop::ColumnCenter::Focused);
                }
                input::Action::CenterVisibleColumns => {
                    self.center_windows(crate::desktop::ColumnCenter::Visible);
                }
                input::Action::ConsumeOrExpel(side) => {
                    self.consume_or_expel(side);
                }
                input::Action::MoveColumn(movement) => {
                    self.move_column(movement);
                }
                input::Action::FocusColumn(target) => {
                    self.focus_column(target);
                }
                input::Action::StripStep(direction) => {
                    self.step_strip(direction);
                }
                input::Action::CycleMemberSize(direction) => {
                    self.size_column(crate::desktop::ColumnSizing::CycleMember(direction));
                }
                input::Action::ResetMemberSize => {
                    self.size_column(crate::desktop::ColumnSizing::ResetMember);
                }
                input::Action::SetColumnWidth(width) => {
                    self.size_column(crate::desktop::ColumnSizing::Set(width));
                }
                input::Action::CycleColumnWidth(direction) => {
                    self.size_column(crate::desktop::ColumnSizing::Cycle(direction));
                }
                input::Action::ToggleFullWidth => {
                    self.size_column(crate::desktop::ColumnSizing::ToggleFullWidth);
                }
                input::Action::GroupToggle => {
                    self.group_toggle();
                }
                input::Action::GroupJoin(direction) => {
                    self.group_join(direction);
                }
                input::Action::GroupLockToggle => {
                    self.group_lock_toggle();
                }
                input::Action::TabBar(action) => {
                    self.set_group_tab_bar(action);
                }
                input::Action::GroupLeave => {
                    self.group_leave();
                }
                input::Action::Tab(selection) => {
                    self.select_tab(selection);
                }
                input::Action::TabMove(direction) => {
                    self.move_tab(direction);
                }
                input::Action::ExpandColumn => {
                    self.size_column(crate::desktop::ColumnSizing::Expand);
                }
                input::Action::MoveFloating(direction, target) => {
                    self.move_focused_floating(direction, target);
                }
                input::Action::GrowFloatingToEdge(direction) => {
                    self.grow_focused_floating_to_edge(direction);
                }
                input::Action::ResizeFloating(axis, direction) => {
                    self.resize_focused_floating(axis, direction);
                }
                input::Action::CycleLayout(direction) => {
                    self.cycle_layout(direction);
                }
                input::Action::ResetLayout(scope) => {
                    self.reset_layout(scope);
                }
                input::Action::ChangeGaps(target, direction) => {
                    self.change_gaps(target, direction);
                }
                input::Action::ToggleGaps => {
                    self.toggle_gaps();
                }
                input::Action::CycleMasterPosition(direction) => {
                    self.cycle_master_position(direction);
                }
                input::Action::ChangeMasterCount(change) => {
                    self.change_master_count(change);
                }
                input::Action::SetLayout(layout) => {
                    self.set_layout(layout);
                }
                input::Action::FocusDirection(direction) => {
                    self.focus_direction(direction);
                }
                input::Action::FocusOrWorkspace(direction) => {
                    self.focus_or_workspace(direction);
                }
                input::Action::FocusOutputTarget(selector) => {
                    self.focus_output_target(&selector);
                }
                input::Action::FocusOutput(direction) => {
                    self.focus_output(direction);
                }
                input::Action::FocusOutputCycle(direction) => {
                    self.cycle_output_focus(direction);
                }
                input::Action::SwapWorkspaceOutput(direction) => {
                    self.swap_workspace_with_adjacent_output(direction);
                }
                input::Action::SwapWorkspaceOutputCycle(direction) => {
                    self.swap_workspace_with_cycled_output(direction);
                }
                input::Action::MoveDirection(direction) => {
                    self.move_focused(direction, None);
                }
                input::Action::MoveOrWorkspace(direction, follow) => {
                    self.move_focused(direction, Some(follow.unwrap_or(true)));
                }
                input::Action::MoveToOutput(direction) => {
                    self.move_focused_to_output(
                        direction,
                        crate::desktop::OutputMoveWorkspace::Visible,
                    );
                }
                input::Action::MoveToOutputTarget(selector) => {
                    self.move_focused_to_output_target(&selector);
                }
                input::Action::MoveToOutputCycle(direction) => {
                    self.cycle_focused_to_output(
                        direction,
                        crate::desktop::OutputMoveWorkspace::Visible,
                    );
                }
                input::Action::MoveToOutputKeepNumber(direction) => {
                    self.move_focused_to_output(
                        direction,
                        crate::desktop::OutputMoveWorkspace::KeepNumber,
                    );
                }
                input::Action::MoveToOutputCycleKeepNumber(direction) => {
                    self.cycle_focused_to_output(
                        direction,
                        crate::desktop::OutputMoveWorkspace::KeepNumber,
                    );
                }
                input::Action::MoveColumnToWorkspace(workspace, follow) => {
                    self.move_focused_column_to_workspace(workspace, follow);
                }
                input::Action::MoveColumnToOutput(target) => {
                    self.move_focused_column_to_output(&target);
                }
                input::Action::MoveToWorkspace(workspace, follow) => {
                    self.move_focused_to_workspace(workspace, follow);
                }
                input::Action::MoveToRelativeWorkspace(direction, follow) => {
                    self.move_focused_to_relative_workspace(direction, follow);
                }
                input::Action::Quit { mode, trigger } => {
                    self.request_quit(mode, trigger.as_deref());
                    if self.shutdown_requested {
                        self.pending_actions.clear();
                        break;
                    }
                }
                input::Action::ReloadConfig => {
                    self.request_config_reload();
                }
                input::Action::DismissError => {
                    self.dismiss_config_error();
                }
                input::Action::ShowBindings => {
                    self.show_bindings();
                }
                input::Action::SetBindingMode(mode) => {
                    self.set_binding_mode(mode);
                }
                input::Action::ResizeFocused(axis, direction) => {
                    self.resize_focused(axis, direction);
                }
                input::Action::SwitchWorkspace { workspace, spawn } => {
                    if let Some(command) = spawn {
                        // A repeated numbered key may otherwise invoke back-and-forth.
                        // Keep an empty selected target in place so its command opens there.
                        if !self.selected_output_shows_empty_workspace(workspace) {
                            self.switch_workspace(workspace);
                        }
                        if !self.is_session_locked()
                            && self.selected_output_shows_empty_workspace(workspace)
                        {
                            let token = self.mint_spawn_token(None);
                            self.processes.launch(
                                &command,
                                token.as_ref().map(|token| token.as_str()),
                                queued.requested_at.elapsed(),
                            );
                        } else {
                            debug!(
                                workspace = workspace.number(),
                                "workspace spawn refused: requested target is not selected and empty"
                            );
                        }
                    } else {
                        self.switch_workspace(workspace);
                    }
                }
                input::Action::SwitchToEmptyWorkspace => self.switch_to_empty_workspace(),
                input::Action::MoveToEmptyWorkspace(follow) => {
                    self.move_focused_to_empty_workspace(follow);
                }
                input::Action::SwitchRelativeWorkspace(direction) => {
                    self.switch_relative_workspace(direction);
                }
                input::Action::SwitchToPreviousWorkspace => {
                    self.switch_to_previous_workspace();
                }
                input::Action::ToggleFloating => {
                    self.toggle_focused_floating();
                }
                input::Action::ToggleAllFloating => {
                    self.toggle_all_floating();
                }
                input::Action::ToggleOpenAsFloating => self.toggle_open_as_floating(),
                input::Action::RaiseFloating => {
                    let _ = self
                        .reorder_focused_floating(crate::desktop::FloatingStackDirection::Raise);
                }
                input::Action::LowerFloating => {
                    let _ = self
                        .reorder_focused_floating(crate::desktop::FloatingStackDirection::Lower);
                }
                input::Action::ToggleOverview(style) => {
                    self.toggle_overview(style);
                }
                input::Action::ToggleOverviewHints => self.toggle_overview_hints(),
                input::Action::OverviewHintKey(key) => self.type_overview_hint(key),
                input::Action::ToggleOpacity => {
                    self.toggle_focused_opacity();
                }
                input::Action::ToggleGamingMode => {
                    self.set_gaming_mode(!self.gaming_mode);
                }
                input::Action::ToggleDebugDamage => {
                    self.set_debug_damage(!self.debug_damage);
                }
                input::Action::ToggleStacking(stacking) => {
                    let class = match stacking {
                        sweets_config::StackingToggle::Above => {
                            crate::desktop::StackingClass::Above
                        }
                        sweets_config::StackingToggle::Below => {
                            crate::desktop::StackingClass::Below
                        }
                    };
                    self.toggle_focused_stacking(class);
                }
                input::Action::MonitorPower(power, target) => {
                    self.apply_monitor_power_binding(power, &target);
                }
                input::Action::TogglePin => {
                    self.toggle_focused_pin();
                }
                input::Action::Scratchpad { name, action } => {
                    if let Err(error) =
                        self.apply_scratchpad_request(&name, action, queued.requested_at.elapsed())
                    {
                        debug!(%name, ?error, "scratchpad binding refused");
                    }
                }
                input::Action::ToggleSpecialWorkspace { name, spawn } => {
                    if let Some(command) = spawn
                        && self.special_workspace_is_empty(&name)
                    {
                        let visible = self.special_workspace_named_visible(&name)
                            || self.toggle_special_workspace(&name);
                        if visible {
                            let token = self.mint_spawn_token(None);
                            self.processes.launch(
                                &command,
                                token.as_ref().map(|token| token.as_str()),
                                queued.requested_at.elapsed(),
                            );
                        }
                    } else {
                        self.toggle_special_workspace(&name);
                    }
                }
                input::Action::MoveToSpecialWorkspace(name) => {
                    self.move_focused_to_special_workspace(&name);
                }
                input::Action::SelectSpecialWorkspace { name, action } => {
                    self.select_special_workspace(&name, action);
                }
                input::Action::ToggleFullscreen => {
                    self.toggle_focused_fullscreen();
                }
                input::Action::ToggleWindowedFullscreen => {
                    self.toggle_focused_windowed_fullscreen();
                }
                input::Action::ToggleMaximize => {
                    self.toggle_focused_maximized();
                }
                input::Action::Minimize => {
                    self.minimize_focused();
                }
                input::Action::RestoreMinimized => {
                    self.restore_last_minimized();
                }
                input::Action::ToggleShortcutsInhibit => {
                    self.toggle_shortcuts_inhibit();
                }
                input::Action::ToggleInput(selector) => {
                    self.backend.toggle_input(&selector);
                }
                input::Action::SetKeyboardLayout(target) => {
                    let _ = self.set_keyboard_layout(target);
                }
            }
        }
        // a press that arrived while the bindings overlay was open closes it
        // only now, after the action that press queued has run
        self.finish_bindings_overlay_input();
    }

    /// queues an action a protocol dispatch matched, which cannot hand one back
    /// to the backend event loop the way physical input does
    pub(crate) fn queue_action(&mut self, dispatched: input::DispatchedAction) {
        let requested_at = Instant::now();
        let grouped = !dispatched.remaining().is_empty();
        let lock_authority = dispatched.lock_authority;
        let mut paired = dispatched.paired.clone();
        dispatched.for_each_member(|action| {
            if grouped {
                debug!(
                    action = action.log_name(),
                    "queued binding action list member"
                );
            }
            self.pending_actions.push_back(QueuedAction {
                action,
                requested_at,
                lock_authority,
                paired: paired.take(),
            });
        });
    }

    fn run_switch_bindings(&mut self, trigger: sweets_config::SwitchTrigger) {
        let commands = self
            .active_config
            .current()
            .switch_bindings()
            .iter()
            .filter(|binding| binding.trigger() == trigger)
            .map(|binding| binding.command().clone())
            .collect::<Vec<_>>();
        for command in commands {
            self.queue_switch_spawn(command);
        }
    }

    fn queue_switch_spawn(&mut self, command: sweets_config::DirectCommand) {
        self.pending_actions.push_back(QueuedAction {
            action: input::Action::Spawn(command),
            requested_at: Instant::now(),
            lock_authority: input::LockAuthority::Allow,
            paired: None,
        });
    }

    fn display_mode(&self) -> crate::rendering::DisplayMode {
        use crate::rendering::DisplayMode;
        if self.is_session_locked() {
            DisplayMode::Secure
        } else if self.debug_damage {
            DisplayMode::DebugDamage
        } else {
            DisplayMode::Normal
        }
    }

    fn set_debug_damage(&mut self, enabled: bool) -> bool {
        if self.debug_damage == enabled {
            return false;
        }
        self.debug_damage = enabled;
        self.request_redraw();
        info!(enabled, "damage overlay changed");
        true
    }

    /// presents the pending redraw requests through the active backend
    fn service_redraw(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        loop {
            if self.presentation_swap_is_incomplete() {
                // the desktop is mid-swap: some participants of the released round own their target
                // buffer while others are still queued behind an acquire point, and the presentation
                // still holds the source geometry.
                return Ok(());
            }
            let every_output = self.take_redraw_requested();
            let only_output = if every_output {
                None
            } else {
                let Some(output) = self.take_cursor_redraw() else {
                    return Ok(());
                };
                Some(output)
            };
            match self.backend {
                Backend::Native(ref backend)
                    if self.native_recovery.waiting_for_output()
                        && backend.rendering_active()
                        && backend.has_outputs() =>
                {
                    self.render_native_resume_outputs(loop_handle);
                }
                Backend::Native(_) => {
                    let _ = self.render_native_outputs_with_queue_recovery(
                        only_output.as_ref(),
                        loop_handle,
                    )?;
                }
                // the headless backend has no display to schedule against, so its
                // frames are produced synchronously here. That is also what makes
                // an automated run deterministic.
                Backend::Headless(_) => self.render_headless_outputs(only_output.as_ref())?,
                Backend::Nested(_) => self.backend.request_redraw(),
            }
            // a round for one output can uncover work for the others, and nothing
            // else would wake the loop to draw it
            if every_output {
                return Ok(());
            }
        }
    }

    fn refresh_on_demand_adaptive_sync(&mut self) {
        if !self.backend.has_on_demand_adaptive_sync() {
            return;
        }
        let eligible_outputs = self.on_demand_adaptive_sync_outputs();
        match self
            .backend
            .refresh_on_demand_adaptive_sync(&eligible_outputs)
        {
            Ok(true) => {
                self.sync_output_administration();
                self.request_redraw();
            }
            Ok(false) => {}
            Err(error) => {
                warn!(%error, "failed to update on-demand adaptive sync; retaining live output state");
                self.sync_output_administration();
                self.request_redraw();
            }
        }
    }

    fn suspend_native_session_policy(&mut self) {
        input::finish_paired_keys(self, None);
        self.settle_visual_presentation();
        self.suspend_capture();
        self.capture_engine.invalidate();
        self.suspend_native_pointer_interactions();
        self.suspend_native_input_method();
        self.cancel_active_grabs();
    }

    pub(crate) fn invalidate_capture_generation(&mut self) {
        self.capture_engine.invalidate();
    }

    pub(crate) fn invalidate_capture_and_scene_resources(&mut self) {
        self.settle_visual_presentation();
        self.capture_engine.invalidate();
        self.backend.invalidate_scene_resources();
    }

    fn dispatch_and_flush(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
        display: &mut Display<State>,
    ) -> Result<(), RuntimeError> {
        display
            .dispatch_clients(self)
            .context("dispatching Wayland clients")?;
        // applying a surviving surface must wait until the destruction callback returns
        self.release_cancelled_explicit_sync_waits();
        self.expire_scratchpad_launches(std::time::Instant::now());
        self.handle_pending_xwayland_failure(loop_handle);
        self.dispatch_x11_selection_transfers();
        self.release_resize_transaction_blockers();
        if let Some(leds) = self.take_pending_keyboard_leds() {
            self.backend.update_keyboard_leds(leds);
        }
        self.enforce_input_method_suspension();
        self.repair_x11_keyboard_grab();
        self.refresh_idle_inhibition();
        self.refresh_recent_windows(self.backend.rendering_active());
        self.refresh_bindings_overlay(self.backend.rendering_active());
        self.refresh_binding_hold(self.backend.rendering_active());
        self.refresh_binding_repeat(self.backend.rendering_active());
        self.refresh_tap_candidate(self.backend.rendering_active());
        self.service_ipc_pick(self.backend.rendering_active(), loop_handle);
        self.service_quit(loop_handle);
        self.process_output_power_requests();
        self.process_output_management_requests();
        if let Some(delay) = self
            .backend
            .native_mut()
            .and_then(crate::backend::NativeBackend::take_rebuild_retry)
        {
            loop_handle
                .insert_source(Timer::from_duration(delay), |_, _, state| {
                    state.retry_refused_output();
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering a refused output's retry")?;
        }
        self.update_hot_corner_timer(loop_handle)?;
        self.process_gamma_requests();
        self.send_pending_color_information();
        self.refresh_cursor_theme();
        self.update_idle_timer(loop_handle)?;
        self.update_cursor_timer(loop_handle)?;
        self.update_cursor_inactivity_timer(loop_handle)?;
        self.update_binding_hold_timer(loop_handle)?;
        self.update_dnd_overview_timer(loop_handle)?;
        self.update_binding_repeat_timer(loop_handle)?;
        self.update_resize_transaction_timer(loop_handle)?;
        if let Some((generation, delay)) = self.take_switcher_reveal_deadline() {
            loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.handle_switcher_reveal_timeout(generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering the recent-windows overlay delay")?;
        }
        if let Some((generation, delay)) = self.take_session_lock_deadline() {
            loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.handle_session_lock_timeout(generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering session-lock surface deadline")?;
        }
        for global in self.take_retired_output_globals() {
            loop_handle
                .insert_source(
                    Timer::from_duration(crate::protocol::OUTPUT_GLOBAL_GRACE),
                    move |_, _, state| {
                        state.remove_output_global(global.clone());
                        TimeoutAction::Drop
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a removed output's cleanup")?;
        }
        for (client, generation) in self.take_ping_deadlines() {
            loop_handle
                .insert_source(
                    Timer::from_duration(crate::protocol::PING_TIMEOUT),
                    move |_, _, state| {
                        state.handle_ping_timeout(client.clone(), generation);
                        TimeoutAction::Drop
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a ping deadline")?;
        }
        for (client, generation) in self.take_force_close_deadlines() {
            loop_handle
                .insert_source(
                    Timer::from_duration(crate::protocol::TERMINATE_GRACE),
                    move |_, _, state| {
                        state.handle_force_close_timeout(client.clone(), generation);
                        TimeoutAction::Drop
                    },
                )
                .map_err(calloop::Error::from)
                .context("registering a force-close deadline")?;
        }
        for pending in self.take_pending_security_contexts() {
            let sandbox = sweets_config::SandboxIdentity::new(
                pending.context.sandbox_engine,
                pending.context.app_id,
            );
            let registered = listener::register_listener_source(
                loop_handle,
                "security-context",
                pending.source,
                pending.slot,
                move |stream, state: &mut State| {
                    trace!(?sandbox, "accepted restricted security-context client");
                    let data = state.new_restricted_connection_data(&stream, sandbox.clone());
                    if let Err(error) = socket::insert_client(state, stream, data) {
                        error!(%error, "failed to register restricted Wayland client");
                    }
                },
            );
            if let Err(error) = registered {
                warn!(%error, "discarded a security-context listener that could not be registered");
            }
        }
        for pending in self.take_pending_dmabuf_imports() {
            if self.backend.import_dmabuf(&pending.dmabuf) {
                let _ = pending.notifier.successful::<State>();
            } else {
                pending.notifier.failed();
            }
        }
        self.prune_disconnected_surfaces();
        if let Some((generation, delay)) = self.take_lock_notice_deadline() {
            loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.handle_lock_notice_timeout(generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering abandoned-lock notice deadline")?;
        }
        if let Some((generation, delay)) = self.take_lock_restart_retry_deadline() {
            loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.handle_lock_restart_retry_timeout(generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering failed-locker retry deadline")?;
        }
        self.cleanup_popups();
        self.release_unpresented_timing(crate::frame::monotonic_now());
        self.request_notify_overlay_renders();
        self.service_redraw(loop_handle)?;
        // a deferred commit is applied only after a render has gone out, which is what an acquire
        // fence does on real hardware.
        if self.deferred_commits.is_some() {
            self.release_deferred_commits();
            self.service_redraw(loop_handle)?;
        }
        self.refresh_render_unfocused_pacing(self.backend.rendering_active());
        self.update_render_unfocused_timer(loop_handle)?;
        self.update_frame_timers(loop_handle);
        self.update_render_timers(loop_handle);
        self.update_commit_timing_timer(loop_handle);
        self.update_scratchpad_timer(loop_handle);
        self.process_pending_captures(loop_handle)?;
        self.watch_snapshot_fences(loop_handle)?;
        self.publish_ipc_events(loop_handle);
        display.flush_clients().context("flushing Wayland clients")
    }

    fn request_notify_overlay_renders(&mut self) {
        self.refresh_overview_hints();
        if let Some(request) = self.take_overview_hints_request()
            && !self
                .notify_loader
                .request(NotifyRequest::OverviewHints(request))
        {
            self.retry_overview_hints();
        }
        if let Some(request) = self.take_overview_numbers_request()
            && !self.notify_loader.request(NotifyRequest::Overview(request))
        {
            self.retry_overview_numbers();
        }
        if let Some(request) = self.take_tab_text_request()
            && !self.notify_loader.request(NotifyRequest::Tabs(request))
        {
            self.retry_tab_text_render();
        }
        if let Some(request) = self.take_config_error_bar_request()
            && !self
                .notify_loader
                .request(NotifyRequest::ConfigError(request))
        {
            self.retry_config_error_bar_render();
        }
        if let Some(request) = self.take_mode_indicator_request()
            && !self
                .notify_loader
                .request(NotifyRequest::ModeIndicator(request))
        {
            self.retry_mode_indicator_render();
        }
        if let Some(request) = self.take_quit_notice_request()
            && !self
                .notify_loader
                .request(NotifyRequest::QuitNotice(request))
        {
            self.retry_quit_notice_render();
        }
        if let Some(request) = self.take_lock_notice_request()
            && !self
                .notify_loader
                .request(NotifyRequest::LockNotice(request))
        {
            self.retry_lock_notice_render();
        }
        if let Some(request) = self.take_switcher_render_request()
            && !self.notify_loader.request(NotifyRequest::Switcher(request))
        {
            self.retry_switcher_render();
        }
        if let Some(request) = self.take_bindings_overlay_request()
            && !self.notify_loader.request(NotifyRequest::Bindings(request))
        {
            self.retry_bindings_overlay_render();
        }
    }

    fn process_output_power_requests(&mut self) {
        let requests = self.take_output_power_requests();
        if requests.is_empty() {
            return;
        }
        for request in requests {
            match self.apply_output_power(&request.output_name, request.powered) {
                Ok(changed) => {
                    if changed {
                        info!(
                            output = request.output_name,
                            powered = request.powered,
                            "applied temporary output power state"
                        );
                    }
                }
                Err(error) => {
                    warn!(
                        output = request.output_name,
                        powered = request.powered,
                        %error,
                        "failed to apply output power request"
                    );
                    self.output_power_failed(&request.output_name);
                }
            }
        }
        self.sync_output_administration();
    }

    fn apply_output_power(
        &mut self,
        output_name: &str,
        powered: bool,
    ) -> Result<bool, crate::backend::BackendOutputPowerError> {
        let changed = self.backend.set_output_power(output_name, powered)?;
        self.output_power_applied(output_name, powered);
        Ok(changed)
    }

    fn process_gamma_requests(&mut self) {
        if !self.backend.rendering_active() {
            self.discard_pending_gamma_requests();
            return;
        }
        for request in self.take_gamma_requests() {
            let output_name = request.output_name.clone();
            let is_set = request.is_set();
            match self.backend.set_gamma(&output_name, request.ramp.clone()) {
                Ok(()) => {}
                Err(error) => {
                    warn!(output = output_name, %error, "failed to apply hardware gamma table");
                    if is_set {
                        let _ = self.backend.set_gamma(&output_name, None);
                        self.forget_gamma_control(&output_name);
                        request.failed();
                    }
                }
            }
        }
    }

    fn sync_output_administration(&mut self) {
        self.sync_retired_gamma_controls();
        match self.backend.output_head_snapshots() {
            Ok(snapshot) => {
                self.sync_output_adaptive_sync(&snapshot);
                self.sync_output_render_deadlines(
                    &snapshot,
                    matches!(self.backend, Backend::Native(_)),
                );
                self.sync_gamma_outputs(&snapshot);
                self.sync_color_outputs(&snapshot);
                self.sync_output_management(snapshot);
            }
            Err(error) => {
                warn!(%error, "failed to refresh output administration state");
            }
        }
    }

    fn sync_retired_gamma_controls(&mut self) {
        let retired_gamma_controls = self.backend.take_retired_gamma_controls();
        self.retire_gamma_controls(&retired_gamma_controls);
    }

    fn update_idle_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        match self.take_idle_timer_update() {
            IdleTimerUpdate::Unchanged => return Ok(()),
            IdleTimerUpdate::Cancel => {
                if let Some(token) = self.idle_timer.take() {
                    loop_handle.remove(token);
                }
                return Ok(());
            }
            IdleTimerUpdate::Schedule { revision, delay } => {
                if let Some(token) = self.idle_timer.take() {
                    loop_handle.remove(token);
                }
                let token = loop_handle
                    .insert_source(Timer::from_duration(delay), move |_, _, state| {
                        state.idle_timer = None;
                        state.handle_idle_timeout(revision);
                        TimeoutAction::Drop
                    })
                    .map_err(calloop::Error::from)
                    .context("registering idle notification deadline")?;
                self.idle_timer = Some(token);
            }
        }
        Ok(())
    }

    fn update_cursor_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        match self.take_cursor_timer_update() {
            CursorTimerUpdate::Unchanged => return Ok(()),
            CursorTimerUpdate::Cancel => {
                if let Some(token) = self.cursor_timer.take() {
                    loop_handle.remove(token);
                }
            }
            CursorTimerUpdate::Schedule { revision, delay } => {
                if let Some(token) = self.cursor_timer.take() {
                    loop_handle.remove(token);
                }
                let token = loop_handle
                    .insert_source(Timer::from_duration(delay), move |_, _, state| {
                        state.cursor_timer = None;
                        state.handle_cursor_timer(revision);
                        TimeoutAction::Drop
                    })
                    .map_err(calloop::Error::from)
                    .context("registering animated cursor frame deadline")?;
                self.cursor_timer = Some(token);
            }
        }
        Ok(())
    }

    fn update_cursor_inactivity_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        match self.take_cursor_inactivity_timer_update() {
            CursorInactivityTimerUpdate::Unchanged => return Ok(()),
            CursorInactivityTimerUpdate::Cancel => {
                if let Some(token) = self.cursor_inactivity_timer.take() {
                    loop_handle.remove(token);
                }
            }
            CursorInactivityTimerUpdate::Schedule { revision, delay } => {
                if let Some(token) = self.cursor_inactivity_timer.take() {
                    loop_handle.remove(token);
                }
                let token = loop_handle
                    .insert_source(Timer::from_duration(delay), move |_, _, state| match state
                        .handle_cursor_inactivity_timeout(revision)
                    {
                        Some(remaining) => TimeoutAction::ToDuration(remaining),
                        None => {
                            state.cursor_inactivity_timer = None;
                            TimeoutAction::Drop
                        }
                    })
                    .map_err(calloop::Error::from)
                    .context("registering cursor inactivity deadline")?;
                self.cursor_inactivity_timer = Some(token);
            }
        }
        Ok(())
    }

    fn update_binding_hold_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let update = self.input_state().take_hold_timer_update();
        if matches!(update, input::HoldTimerUpdate::Unchanged) {
            return Ok(());
        }
        if let Some(token) = self.binding_hold_timer.take() {
            loop_handle.remove(token);
        }
        let input::HoldTimerUpdate::Schedule { revision, deadline } = update else {
            return Ok(());
        };
        let token = loop_handle
            .insert_source(Timer::from_deadline(deadline), move |_, _, state| {
                state.binding_hold_timer = None;
                state.handle_binding_hold_timeout(revision, state.backend.rendering_active());
                TimeoutAction::Drop
            })
            .map_err(calloop::Error::from)
            .context("registering binding hold deadline")?;
        self.binding_hold_timer = Some(token);
        Ok(())
    }

    /// registers the tick of a binding whose key is held
    fn update_binding_repeat_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        let update = self.take_binding_repeat_timer_update();
        if matches!(update, input::BindingRepeatTimerUpdate::Unchanged) {
            return Ok(());
        }
        if let Some(token) = self.binding_repeat_timer.take() {
            loop_handle.remove(token);
        }
        let input::BindingRepeatTimerUpdate::Schedule { revision, delay } = update else {
            return Ok(());
        };
        let token = loop_handle
            .insert_source(Timer::from_duration(delay), move |_, _, state| match state
                .handle_binding_repeat_tick(revision)
            {
                Some(interval) => TimeoutAction::ToDuration(interval),
                None => {
                    state.binding_repeat_timer = None;
                    TimeoutAction::Drop
                }
            })
            .map_err(calloop::Error::from)
            .context("registering binding repeat tick")?;
        self.binding_repeat_timer = Some(token);
        Ok(())
    }

    /// registers the capped `render_unfocused` pacing tick
    fn update_render_unfocused_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        match self.take_render_unfocused_timer_update() {
            RenderUnfocusedTimerUpdate::Unchanged => return Ok(()),
            RenderUnfocusedTimerUpdate::Cancel => {
                if let Some(token) = self.render_unfocused_timer.take() {
                    loop_handle.remove(token);
                }
            }
            RenderUnfocusedTimerUpdate::Schedule { revision, delay } => {
                if let Some(token) = self.render_unfocused_timer.take() {
                    loop_handle.remove(token);
                }
                let token = loop_handle
                    .insert_source(Timer::from_duration(delay), move |_, _, state| {
                        let time = state.backend.elapsed();
                        let presenting = state.backend.rendering_active();
                        match state.handle_render_unfocused_tick(revision, time, presenting) {
                            Some(delay) => TimeoutAction::ToDuration(delay),
                            None => {
                                state.render_unfocused_timer = None;
                                TimeoutAction::Drop
                            }
                        }
                    })
                    .map_err(calloop::Error::from)
                    .context("registering render_unfocused pacing tick")?;
                self.render_unfocused_timer = Some(token);
            }
        }
        Ok(())
    }

    fn update_resize_transaction_timer(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        use crate::shell::ResizeTransactionTimerUpdate;

        match self.take_resize_transaction_timer_update() {
            ResizeTransactionTimerUpdate::Unchanged => return Ok(()),
            ResizeTransactionTimerUpdate::Cancel => {
                if let Some(token) = self.resize_transaction_timer.take() {
                    loop_handle.remove(token);
                }
            }
            ResizeTransactionTimerUpdate::Schedule { generation, delay } => {
                if let Some(token) = self.resize_transaction_timer.take() {
                    loop_handle.remove(token);
                }
                let token = loop_handle
                    .insert_source(Timer::from_duration(delay), move |_, _, state| {
                        state.resize_transaction_timer = None;
                        state.handle_resize_transaction_timeout(generation);
                        TimeoutAction::Drop
                    })
                    .map_err(calloop::Error::from)
                    .context("registering synchronized resize deadline")?;
                self.resize_transaction_timer = Some(token);
            }
        }
        Ok(())
    }

    fn update_frame_timers(&mut self, loop_handle: &calloop::LoopHandle<'static, State>) {
        let active_names = self.frame_output_names();
        let retired = self
            .frame_timers
            .keys()
            .filter(|name| !active_names.contains(name))
            .cloned()
            .collect::<Vec<_>>();
        for output_name in retired {
            if let Some(token) = self.frame_timers.remove(&output_name) {
                loop_handle.remove(token);
            }
        }

        for update in self.take_frame_timer_updates() {
            match update {
                crate::protocol::FrameTimerUpdate::Cancel { output_name } => {
                    if let Some(token) = self.frame_timers.remove(&output_name) {
                        loop_handle.remove(token);
                    }
                }
                crate::protocol::FrameTimerUpdate::Schedule {
                    output_name,
                    generation,
                    delay,
                } => {
                    if let Some(token) = self.frame_timers.remove(&output_name) {
                        loop_handle.remove(token);
                    }
                    let timer_output = output_name.clone();
                    match loop_handle.insert_source(
                        Timer::from_duration(delay),
                        move |_, _, state| {
                            state.frame_timers.remove(&timer_output);
                            let callback_time = state.backend.elapsed();
                            state.handle_frame_timer(&timer_output, generation, callback_time);
                            TimeoutAction::Drop
                        },
                    ) {
                        Ok(token) => {
                            self.frame_timers.insert(output_name, token);
                        }
                        Err(error) => {
                            warn!(output = output_name, %error, "could not register estimated-vblank frame timer");
                            let callback_time = self.backend.elapsed();
                            self.handle_frame_timer_failure(
                                &output_name,
                                generation,
                                callback_time,
                            );
                        }
                    }
                }
            }
        }
    }

    fn update_commit_timing_timer(&mut self, loop_handle: &calloop::LoopHandle<'static, State>) {
        let next_wake = self.next_commit_timing_wake();
        if self
            .commit_timing_timer
            .as_ref()
            .is_some_and(|(_, wake)| Some(*wake) == next_wake)
        {
            return;
        }
        if let Some((token, _)) = self.commit_timing_timer.take() {
            loop_handle.remove(token);
        }
        let Some(wake) = next_wake else {
            return;
        };
        let now = crate::frame::monotonic_now();
        match loop_handle.insert_source(
            Timer::from_duration(wake.saturating_sub(now)),
            move |_, _, state| {
                state.commit_timing_timer = None;
                state.handle_commit_timing_wakeup(crate::frame::monotonic_now());
                TimeoutAction::Drop
            },
        ) {
            Ok(token) => self.commit_timing_timer = Some((token, wake)),
            Err(error) => {
                warn!(%error, "could not register commit-timing deadline");
                self.handle_commit_timing_wakeup(now);
            }
        }
    }
}

struct QueuedAction {
    action: input::Action,
    requested_at: Instant,
    lock_authority: input::LockAuthority,
    paired: Option<input::PairedDispatch>,
}

#[derive(Debug)]
pub struct RuntimeError {
    operation: &'static str,
    source: Box<dyn Error>,
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.operation, self.source)
    }
}

impl Error for RuntimeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.source.as_ref())
    }
}

impl RuntimeError {
    fn message(message: &'static str) -> Self {
        Self {
            operation: message,
            source: Box::new(std::io::Error::other(message)),
        }
    }

    fn with_source(operation: &'static str, source: impl Error + 'static) -> Self {
        Self {
            operation,
            source: Box::new(source),
        }
    }
}

trait ResultContext<T> {
    fn context(self, operation: &'static str) -> Result<T, RuntimeError>;
}

impl<T, E> ResultContext<T> for Result<T, E>
where
    E: Error + 'static,
{
    fn context(self, operation: &'static str) -> Result<T, RuntimeError> {
        self.map_err(|source| RuntimeError {
            operation,
            source: Box::new(source),
        })
    }
}
