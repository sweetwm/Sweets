mod bindings;
mod capture;
mod config;
mod dnd;
mod gaming;
mod ipc;
mod lid;
mod native;
mod native_recovery;
mod remembered_geometry;
mod render_deadline;
mod startup;
pub(crate) mod xwayland;

use std::{
    collections::{HashMap, VecDeque},
    error::Error,
    ffi::OsString,
    fmt,
    sync::Arc,
    time::Instant,
};

use calloop::{
    EventLoop, RegistrationToken,
    signals::Signal,
    timer::{TimeoutAction, Timer},
};
use smithay::{backend::winit::WinitEvent, reexports::wayland_server::Display};
use tracing::{debug, error, info, trace, warn};

use crate::{
    backend::{Backend, NativeRenderStatus},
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
    config: &crate::config::StartupConfig,
    backend: crate::backend::BackendMode,
) -> Result<(), RuntimeError> {
    Runtime::new(config, backend)?.run()
}

struct Runtime {
    // options make the late teardown order explicit and keep Drop idempotent
    // when startup or the event loop unwinds partway through shutdown.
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
                let state = self.state.as_ref().expect("runtime state is present");
                if state.shutdown_requested || state.fatal_error.is_some() {
                    break;
                }
                self.event_loop
                    .as_mut()
                    .expect("runtime event loop is present")
                    .dispatch(None, self.state.as_mut().expect("runtime state is present"))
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
        state.ipc.shutdown(&loop_handle);
        state.release_all_timing();
        state.shutdown_input_method();
        state.cancel_active_grabs();
        {
            let runtime = &mut **state;
            runtime.session.stop(&mut runtime.processes);
        }
        state.stop_xwm();
        state.xwayland.stop(&loop_handle);
        let _ = state.processes.reap_finished();
        info!("stopping Wayland event loop");
        state.shutdown_native_backend(&loop_handle);
        let result = event_loop_result.and_then(|()| match state.fatal_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        });
        drop(loop_handle);
        self.teardown_late_runtime();
        result
    }

    fn teardown_late_runtime(&mut self) {
        if self.state.is_none() && self.display.is_none() && self.event_loop.is_none() {
            return;
        }

        if let (Some(state), Some(event_loop)) = (self.state.as_mut(), self.event_loop.as_ref()) {
            let loop_handle = event_loop.handle();
            state.shutdown_explicit_sync(&loop_handle);
            state.shutdown_native_backend(&loop_handle);

            state.persist_remembered_geometry();
            info!("late runtime teardown phase: stopping background workers");
            state.shutdown_background_workers();
            info!("late runtime teardown phase complete: stopped background workers");
        }

        if let Some(event_loop) = self.event_loop.take() {
            info!("late runtime teardown phase: releasing event-loop sources");
            drop(event_loop);
            info!("late runtime teardown phase complete: released event-loop sources");
        }
        if let Some(state) = self.state.take() {
            info!("late runtime teardown phase: releasing compositor and protocol state");
            drop(state);
            info!("late runtime teardown phase complete: released compositor and protocol state");
        }
        if let Some(display) = self.display.take() {
            info!("late runtime teardown phase: releasing Wayland display");
            drop(display);
            info!("late runtime teardown phase complete: released Wayland display");
        }
        info!("late runtime teardown complete");
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.teardown_late_runtime();
    }
}

pub(crate) struct RuntimeData {
    // native backend devices are released explicitly before protocol state.
    backend: Backend,
    // keep submitted capture jobs after the backend so Rust's declaration-order
    // field drop releases the renderer before any timed-out client buffer.
    capture_fences: capture::CaptureFenceJobs,
    capture_engine: CaptureEngine,
    _cursor_worker: CursorWorker,
    _notify_worker: NotifyWorker,
    notify_loader: NotifyLoader,
    processes: ProcessLauncher,
    session: SessionManager,
    xwayland: xwayland::XWaylandRuntime,
    active_config: ActiveConfig,
    gaming_mode: bool,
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
    dnd_overview_timer: Option<(RegistrationToken, (smithay::utils::Serial, u64))>,
    render_unfocused_timer: Option<RegistrationToken>,
    resize_transaction_timer: Option<RegistrationToken>,
    frame_timers: HashMap<String, RegistrationToken>,
    render_timers: HashMap<String, RegistrationToken>,
    commit_timing_timer: Option<(RegistrationToken, std::time::Duration)>,
    session_timer: Option<RegistrationToken>,
    native_recovery: native_recovery::NativeRecovery,
    native_queue_retry_timer: Option<RegistrationToken>,
    native_sources: Option<native::NativeSourceTokens>,
    shutdown_requested: bool,
    fatal_error: Option<RuntimeError>,
}

impl RuntimeData {
    fn shutdown_background_workers(&mut self) {
        self.config_watcher.shutdown();
        self.config_reloader.shutdown();
        if let Some(writer) = &mut self.geometry_writer {
            writer.shutdown();
        }
        self._cursor_worker.shutdown();
        self._notify_worker.shutdown();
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
            WinitEvent::Resized { .. } | WinitEvent::Focus(_) => {}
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
                input::Action::FocusLast => {
                    self.focus_last();
                }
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
                input::Action::FocusUrgent => {
                    self.focus_urgent();
                }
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
                    self.center_focused_window();
                }
                input::Action::ConsumeOrExpel(side) => {
                    self.consume_or_expel(side);
                }
                input::Action::MoveColumn(side) => {
                    self.move_column(side);
                }
                input::Action::FocusColumn(edge) => {
                    self.focus_column_edge(edge);
                }
                input::Action::CycleMemberSize(direction) => {
                    self.size_column(crate::desktop::ColumnSizing::CycleMember(direction));
                }
                input::Action::ResetMemberSize => {
                    self.size_column(crate::desktop::ColumnSizing::ResetMember);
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
                    self.move_focused(direction);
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
                input::Action::MoveColumnToWorkspace(workspace) => {
                    self.move_focused_column_to_workspace(workspace);
                }
                input::Action::MoveToWorkspace(workspace) => {
                    self.move_focused_to_workspace(workspace);
                }
                input::Action::MoveToRelativeWorkspace(direction) => {
                    self.move_focused_to_relative_workspace(direction);
                }
                input::Action::Quit { confirm, trigger } => {
                    let style = self.active_config.current().mode_indicator().clone();
                    if self.request_quit(confirm, trigger.as_deref(), &style) {
                        info!("quit binding requested compositor shutdown");
                        self.shutdown_requested = true;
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
                input::Action::MoveToEmptyWorkspace => self.move_focused_to_empty_workspace(),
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
                input::Action::RaiseFloating => {
                    let _ = self
                        .reorder_focused_floating(crate::desktop::FloatingStackDirection::Raise);
                }
                input::Action::LowerFloating => {
                    let _ = self
                        .reorder_focused_floating(crate::desktop::FloatingStackDirection::Lower);
                }
                input::Action::ToggleOverview => {
                    self.toggle_overview();
                }
                input::Action::ToggleOverviewHints => self.toggle_overview_hints(),
                input::Action::OverviewHintKey(key) => self.type_overview_hint(key),
                input::Action::ToggleOpacity => {
                    self.toggle_focused_opacity();
                }
                input::Action::ToggleGamingMode => {
                    self.set_gaming_mode(!self.gaming_mode);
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
                input::Action::MonitorPower(power) => {
                    let Some(output) = self.selected_output_name().map(str::to_owned) else {
                        debug!("monitor power: no output is selected");
                        continue;
                    };
                    let powered = match power {
                        sweets_config::MonitorPower::On => true,
                        sweets_config::MonitorPower::Off => false,
                        sweets_config::MonitorPower::Toggle => !self.output_is_powered(&output),
                    };
                    match self.apply_output_power(&output, powered) {
                        Ok(changed) if changed => {
                            info!(%output, powered, "applied monitor power binding")
                        }
                        Ok(_) => debug!(%output, powered, "monitor power binding was a no-op"),
                        Err(error) => {
                            debug!(%output, powered, %error, "monitor power binding was refused")
                        }
                    }
                }
                input::Action::TogglePin => {
                    self.toggle_focused_pin();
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
        });
    }

    /// presents one pending redraw request through the active backend.
    fn service_redraw(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        if self.presentation_swap_is_incomplete() {
            // the desktop is mid-swap: some participants of the released round own their target
            // buffer while others are still queued behind an acquire point, and the presentation
            // still holds the source geometry.
            return Ok(());
        }
        if !self.take_redraw_requested() {
            return Ok(());
        }
        match self.backend {
            Backend::Native(_) => {
                let _ = self.render_native_outputs_with_queue_recovery(None, loop_handle)?;
            }
            // the headless backend has no display to schedule against, so its
            // frames are produced synchronously here. That is also what makes
            // an automated run deterministic.
            Backend::Headless(_) => self.render_headless_outputs()?,
            Backend::Nested(_) => self.backend.request_redraw(),
        }
        Ok(())
    }

    /// renders every powered headless output through the ordinary per-output
    /// frame path used by the display backends.
    fn render_headless_outputs(&mut self) -> Result<(), RuntimeError> {
        let outputs = self
            .backend
            .outputs()
            .into_iter()
            .map(|(output, _)| output)
            .collect::<Vec<_>>();
        if self.animation_profile_enabled() {
            let names = outputs
                .iter()
                .map(smithay::output::Output::name)
                .collect::<Vec<_>>();
            self.retain_animation_profile_outputs(&names);
        }
        let sampled_at = crate::frame::monotonic_now();
        self.refresh_geometry_motion_pacing();
        let ready_outputs = outputs
            .iter()
            .map(smithay::output::Output::name)
            .collect::<Vec<_>>();
        self.advance_drag_scroll(sampled_at, &ready_outputs);
        self.prepare_window_relayout_frame(sampled_at, &ready_outputs);
        self.prepare_border_frame(sampled_at);
        self.prepare_opacity_frame(sampled_at);
        for output in &outputs {
            self.render_headless_output(output)?;
        }
        if !outputs.is_empty() && self.accept_border_frame() {
            self.request_redraw();
        }
        if !outputs.is_empty() && self.accept_opacity_frame() {
            self.request_redraw();
        }
        for output in &outputs {
            if self.accept_window_relayout_frame(&output.name()) {
                self.request_redraw();
            }
        }
        // Materialization may release a queued capture. Every geometry owner
        // must first accept the pixels all outputs just rendered.
        for output in &outputs {
            if self.materialize_window_resize_frame(&output.name()) {
                self.request_redraw();
            }
        }
        Ok(())
    }

    fn render_headless_output(
        &mut self,
        output: &smithay::output::Output,
    ) -> Result<(), RuntimeError> {
        let name = output.name();
        let now = crate::frame::monotonic_now();
        let target = self.output_frame_target(output, now);
        self.prepare_output_timing(output, target);
        self.prepare_window_move_frame(&name, target);
        self.prepare_window_resize_frame(&name, target);
        self.prepare_window_open_frame(&name, target);
        self.prepare_window_close_frame(&name, target);
        self.prepare_workspace_transition_frame(&name, target);
        self.prepare_layer_frame(&name, target);
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let secure_scene = self.is_session_locked();
        let Backend::Headless(backend) = &mut self.backend else {
            return Ok(());
        };
        let status = match backend.render(&name, &surfaces, &cursor, secure_scene) {
            Ok(status) => status,
            Err(error) => {
                self.settle_visual_presentation();
                return Err(error).context("rendering a headless output");
            }
        };
        let callback_time = self.backend.elapsed();
        if status.secure_presented {
            self.session_lock_output_presented(output);
        }
        // a headless frame is complete when `render` returns, so this is the same boundary the
        // display backends use: the renderer has taken its immutable source/destination copy, which
        // is what releases a round queued behind a live resize.
        if status.resize_failed || status.opening_failed {
            self.settle_window_relayout();
            self.settle_window_open_fades();
            if status.opening_failed {
                self.settle_special_workspace_transition();
            }
            self.resume_queued_resize_transaction();
            self.request_redraw();
        }
        if status.closing_failed {
            self.settle_window_close_fades();
            if self.settle_layer_close_transitions() {
                tracing::debug!(
                    output = name,
                    "settled a layer close animation: its image was unavailable"
                );
            }
            self.request_redraw();
        }
        if self.accept_window_move_frame(&name) {
            self.request_redraw();
        }
        if !status.resize_failed && self.accept_window_resize_frame(&name) {
            self.request_redraw();
        }
        if !status.opening_failed && self.accept_window_open_frame(&name) {
            self.request_redraw();
        }
        if !status.closing_failed && self.accept_window_close_frame(&name) {
            self.request_redraw();
        }
        if self.accept_workspace_transition_frame(&name) {
            self.request_redraw();
        }
        if self.accept_layer_frame(&name) {
            self.request_redraw();
        }
        if status.submitted {
            if let Some(states) = status.states.as_ref() {
                self.record_output_render_submission(output, states);
            }
            self.output_frame_submitted(output, now);
            self.output_frame_presented(
                output,
                status.presented_at.unwrap_or(now),
                status.presentation_sequence,
            );
            self.send_frame_callbacks(output, callback_time);
        } else {
            self.output_frame_no_damage(output, now);
        }
        self.record_animation_profile(
            &name,
            status.submitted,
            animation_fallback_count(
                status.resize_failed,
                status.opening_failed,
                status.closing_failed,
            ),
            Some(status.animation_resources),
        );
        Ok(())
    }

    fn render_nested_output(&mut self) -> Result<(), RuntimeError> {
        let output = self
            .backend
            .nested_mut()
            .map(|backend| backend.output().clone())
            .ok_or_else(|| RuntimeError::message("native backend cannot render a nested frame"))?;
        if self.animation_profile_enabled() {
            self.retain_animation_profile_outputs(&[output.name()]);
        }
        let now = crate::frame::monotonic_now();
        let target = self.output_frame_target(&output, now);
        self.refresh_geometry_motion_pacing();
        self.advance_drag_scroll(now, &[output.name()]);
        self.prepare_window_relayout_frame(now, &[output.name()]);
        self.prepare_border_frame(now);
        self.prepare_opacity_frame(now);
        self.prepare_output_timing(&output, target);
        self.prepare_window_move_frame(&output.name(), target);
        self.prepare_window_resize_frame(&output.name(), target);
        self.prepare_window_open_frame(&output.name(), target);
        self.prepare_window_close_frame(&output.name(), target);
        self.prepare_workspace_transition_frame(&output.name(), target);
        self.prepare_layer_frame(&output.name(), target);
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let secure_scene = self.is_session_locked();
        let backend = self
            .backend
            .nested_mut()
            .ok_or_else(|| RuntimeError::message("native backend cannot render a nested frame"))?;
        let status = match backend.render(&surfaces, &cursor, secure_scene) {
            Ok(status) => status,
            Err(error) => {
                self.settle_visual_presentation();
                return Err(error).context("rendering the nested output");
            }
        };
        let callback_time = backend.elapsed();
        if status.resize_failed || status.opening_failed {
            self.settle_window_relayout();
            self.settle_window_open_fades();
            if status.opening_failed {
                self.settle_special_workspace_transition();
            }
            self.resume_queued_resize_transaction();
            self.request_redraw();
        }
        if status.closing_failed {
            self.settle_window_close_fades();
            if self.settle_layer_close_transitions() {
                tracing::debug!("settled a layer close animation: its image was unavailable");
            }
            self.request_redraw();
        }
        if self.accept_border_frame() {
            self.request_redraw();
        }
        if self.accept_opacity_frame() {
            self.request_redraw();
        }
        if self.accept_window_relayout_frame(&output.name()) {
            self.request_redraw();
        }
        if status.secure_presented {
            self.session_lock_output_presented(&output);
        }
        if status.submitted {
            if self.accept_window_move_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.resize_failed && self.accept_window_resize_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.opening_failed && self.accept_window_open_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.closing_failed && self.accept_window_close_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_workspace_transition_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_layer_frame(&output.name()) {
                self.request_redraw();
            }
            if let Some(states) = status.states.as_ref() {
                self.record_output_render_submission(&output, states);
            }
            self.output_frame_submitted(&output, now);
            self.output_frame_presented(
                &output,
                status.presented_at.unwrap_or(now),
                status.presentation_sequence,
            );
            self.send_frame_callbacks(&output, callback_time);
        } else {
            if self.accept_window_move_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.resize_failed && self.accept_window_resize_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.opening_failed && self.accept_window_open_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.closing_failed && self.accept_window_close_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_workspace_transition_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_layer_frame(&output.name()) {
                self.request_redraw();
            }
            self.output_frame_no_damage(&output, now);
        }
        if !status.resize_failed && self.materialize_window_resize_frame(&output.name()) {
            self.request_redraw();
        }
        self.record_animation_profile(
            &output.name(),
            status.submitted,
            animation_fallback_count(
                status.resize_failed,
                status.opening_failed,
                status.closing_failed,
            ),
            status.animation_resources,
        );
        Ok(())
    }

    fn render_native_outputs(
        &mut self,
        only_output: Option<&smithay::output::Output>,
    ) -> Result<NativeRenderStatus, RuntimeError> {
        let now = crate::frame::monotonic_now();
        let outputs = self.backend.outputs();
        if self.animation_profile_enabled() {
            self.retain_animation_profile_outputs(
                &outputs
                    .iter()
                    .map(|(output, _)| output.name())
                    .collect::<Vec<_>>(),
            );
        }
        // select before sampling so a delayed output keeps its last accepted geometry
        let output_targets = outputs
            .into_iter()
            .filter(|(output, _)| only_output.is_none_or(|selected| selected == output))
            .filter_map(|(output, _)| {
                let ready = matches!(&self.backend, Backend::Native(backend) if backend.output_render_ready(&output));
                if ready && !self.output_render_due(&output, now) { return None; }
                let target = self.output_frame_target(&output, now);
                Some((output, target))
            })
            .collect::<Vec<_>>();
        if output_targets.is_empty() {
            return Ok(NativeRenderStatus::default());
        }
        let selected_outputs = output_targets
            .iter()
            .map(|(output, _)| output.clone())
            .collect::<Vec<_>>();
        self.refresh_geometry_motion_pacing();
        let ready_outputs = output_targets.iter().filter(|(output, _)| {
            matches!(&self.backend, Backend::Native(backend) if backend.output_render_ready(output))
        }).map(|(output, _)| output.name()).collect::<Vec<_>>();
        self.advance_drag_scroll(now, &ready_outputs);
        self.prepare_window_relayout_frame(now, &ready_outputs);
        self.prepare_border_frame(now);
        self.prepare_opacity_frame(now);
        for (output, target) in &output_targets {
            self.prepare_output_timing(output, *target);
            self.prepare_window_move_frame(&output.name(), *target);
            self.prepare_window_resize_frame(&output.name(), *target);
            self.prepare_window_open_frame(&output.name(), *target);
            self.prepare_window_close_frame(&output.name(), *target);
            self.prepare_workspace_transition_frame(&output.name(), *target);
            self.prepare_layer_frame(&output.name(), *target);
        }
        let surfaces = self.scene_elements(crate::capture::ScenePurpose::Display);
        let cursor = self.cursor_snapshot();
        let secure_scene = self.is_session_locked();
        let fullscreen_outputs = self.primary_scanout_candidate_outputs();
        let backend = self
            .backend
            .native_mut()
            .ok_or_else(|| RuntimeError::message("nested backend cannot render a native frame"))?;
        let status = match backend.render(
            &selected_outputs,
            &surfaces,
            &cursor,
            secure_scene,
            &fullscreen_outputs,
        ) {
            Ok(status) => status,
            Err(error) => {
                self.settle_visual_presentation();
                return Err(error).context("rendering native outputs");
            }
        };
        let callback_time = backend.elapsed();
        if status.session_deactivated {
            self.settle_visual_presentation();
            self.suspend_native_session_policy();
            return Ok(status);
        }
        if status.resize_failed || status.opening_failed {
            self.settle_window_relayout();
            self.settle_window_open_fades();
            if status.opening_failed {
                self.settle_special_workspace_transition();
            }
            self.resume_queued_resize_transaction();
            self.request_redraw();
        }
        if status.closing_failed {
            self.settle_window_close_fades();
            if self.settle_layer_close_transitions() {
                tracing::debug!("settled a layer close animation: its image was unavailable");
            }
            self.request_redraw();
        }
        let rendered_output =
            !status.queued_outputs.is_empty() || !status.no_damage_outputs.is_empty();
        if rendered_output && self.accept_border_frame() {
            self.request_redraw();
        }
        if rendered_output && self.accept_opacity_frame() {
            self.request_redraw();
        }
        for output in status
            .queued_outputs
            .iter()
            .chain(&status.no_damage_outputs)
        {
            if self.accept_window_relayout_frame(&output.name()) {
                self.request_redraw();
            }
        }
        for frame in &status.frame_states {
            let submitted = status.queued_outputs.contains(&frame.output);
            self.apply_output_render_state(
                &frame.output,
                &frame.states,
                &frame.dmabuf_feedback.render,
                &frame.dmabuf_feedback.scanout,
                submitted,
            );
        }
        self.refresh_on_demand_adaptive_sync();
        let mut animation_fallbacks = animation_fallback_count(
            status.resize_failed,
            status.opening_failed,
            status.closing_failed,
        );
        for output in &status.queued_outputs {
            if self.accept_window_move_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.resize_failed && self.accept_window_resize_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.opening_failed && self.accept_window_open_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.closing_failed && self.accept_window_close_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_workspace_transition_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_layer_frame(&output.name()) {
                self.request_redraw();
            }
            self.output_frame_submitted(output, now);
            self.send_frame_callbacks(output, callback_time);
            let resources = status
                .animation_resources
                .iter()
                .find_map(|(candidate, resources)| (candidate == output).then_some(*resources));
            self.record_animation_profile(
                &output.name(),
                true,
                std::mem::take(&mut animation_fallbacks),
                resources,
            );
        }
        for output in &status.no_damage_outputs {
            if self.accept_window_move_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.resize_failed && self.accept_window_resize_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.opening_failed && self.accept_window_open_frame(&output.name()) {
                self.request_redraw();
            }
            if !status.closing_failed && self.accept_window_close_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_workspace_transition_frame(&output.name()) {
                self.request_redraw();
            }
            if self.accept_layer_frame(&output.name()) {
                self.request_redraw();
            }
            self.output_frame_no_damage(output, now);
            let resources = status
                .animation_resources
                .iter()
                .find_map(|(candidate, resources)| (candidate == output).then_some(*resources));
            self.record_animation_profile(
                &output.name(),
                false,
                std::mem::take(&mut animation_fallbacks),
                resources,
            );
        }
        // Release a queued retarget only after every submitted participant's
        // geometry has caught up with its renderer's retained image.
        if !status.resize_failed {
            for output in status
                .queued_outputs
                .iter()
                .chain(&status.no_damage_outputs)
            {
                if self.materialize_window_resize_frame(&output.name()) {
                    self.request_redraw();
                }
            }
        }
        Ok(status)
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
        self.handle_pending_xwayland_failure(loop_handle);
        self.dispatch_x11_selection_transfers();
        self.release_resize_transaction_blockers();
        if let Some(leds) = self.take_pending_keyboard_leds() {
            self.backend.update_keyboard_leds(leds);
        }
        self.enforce_input_method_suspension();
        self.repair_x11_keyboard_grab();
        self.refresh_idle_inhibition();
        self.refresh_render_unfocused_pacing(self.backend.rendering_active());
        self.refresh_recent_windows(self.backend.rendering_active());
        self.refresh_bindings_overlay(self.backend.rendering_active());
        self.refresh_binding_hold(self.backend.rendering_active());
        self.refresh_binding_repeat(self.backend.rendering_active());
        self.refresh_tap_candidate(self.backend.rendering_active());
        self.process_output_power_requests();
        self.process_output_management_requests();
        self.process_gamma_requests();
        self.send_pending_color_information();
        self.refresh_cursor_theme();
        self.update_idle_timer(loop_handle)?;
        self.update_cursor_timer(loop_handle)?;
        self.update_cursor_inactivity_timer(loop_handle)?;
        self.update_binding_hold_timer(loop_handle)?;
        self.update_dnd_overview_timer(loop_handle)?;
        self.update_binding_repeat_timer(loop_handle)?;
        self.update_render_unfocused_timer(loop_handle)?;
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
        if let Some((generation, delay)) = self.take_quit_confirmation_deadline() {
            loop_handle
                .insert_source(Timer::from_duration(delay), move |_, _, state| {
                    state.handle_quit_confirmation_timeout(generation);
                    TimeoutAction::Drop
                })
                .map_err(calloop::Error::from)
                .context("registering quit confirmation deadline")?;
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
        for (source, context) in self.take_pending_security_contexts() {
            let sandbox =
                sweets_config::SandboxIdentity::new(context.sandbox_engine, context.app_id);
            loop_handle
                .insert_source(source, move |stream, _, state| {
                    trace!(?sandbox, "accepted restricted security-context client");
                    let data = state.new_restricted_connection_data(&stream, sandbox.clone());
                    if let Err(error) = state.display_handle.insert_client(stream, Arc::new(data)) {
                        error!(%error, "failed to register restricted Wayland client");
                    }
                })
                .map_err(calloop::Error::from)
                .context("registering a security-context listener")?;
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
        self.update_frame_timers(loop_handle);
        self.update_render_timers(loop_handle);
        self.update_commit_timing_timer(loop_handle);
        self.process_pending_captures(loop_handle)?;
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
            match self
                .backend
                .set_output_power(&request.output_name, request.powered)
            {
                Ok(changed) => {
                    self.output_power_applied(&request.output_name, request.powered);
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
        self.sync_output_administration();
        Ok(changed)
    }

    fn process_output_management_requests(&mut self) {
        for request in self.take_output_management_requests() {
            if !self.output_management_request_is_current(&request) {
                request.cancelled();
                continue;
            }
            if !request.apply {
                match self.backend.validate_monitor_rules(&request.rules) {
                    Ok(()) => request.succeeded(),
                    Err(error) => {
                        warn!(%error, "rejected output-management test");
                        request.failed();
                    }
                }
                continue;
            }

            if let Err(error) = self.backend.validate_monitor_rules(&request.rules) {
                warn!(%error, "rejected output-management apply before mutation");
                request.failed();
                continue;
            }
            match self.backend.apply_runtime_monitor_rules(&request.rules) {
                Ok(changed) => {
                    if changed {
                        let workspace_rules =
                            self.active_config.current().workspace_rules().to_vec();
                        let display = self.display_handle.clone();
                        let outputs = self.backend.outputs();
                        let power_states = self.backend.output_power_states();
                        let dma_configs = self.backend.capture_dma_configs();
                        self.sync_outputs_with_workspace_rules(&display, outputs, &workspace_rules);
                        self.sync_output_power_modes(&power_states);
                        self.update_capture_dma_configs(dma_configs);
                        self.capture_engine.invalidate();
                    }
                    self.sync_output_administration();
                    request.succeeded();
                    info!(changed, "applied runtime output-management override");
                }
                Err(error) => {
                    warn!(%error, "rejected output-management apply");
                    self.sync_output_administration();
                    request.failed();
                }
            }
        }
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
        let next_deadline = self.next_commit_timing_deadline();
        if self
            .commit_timing_timer
            .as_ref()
            .is_some_and(|(_, deadline)| Some(*deadline) == next_deadline)
        {
            return;
        }
        if let Some((token, _)) = self.commit_timing_timer.take() {
            loop_handle.remove(token);
        }
        let Some(deadline) = next_deadline else {
            return;
        };
        let now = crate::frame::monotonic_now();
        let delay = self.commit_timing_wakeup(deadline, now);
        match loop_handle.insert_source(Timer::from_duration(delay), move |_, _, state| {
            state.commit_timing_timer = None;
            state.handle_commit_timing_wakeup(crate::frame::monotonic_now());
            TimeoutAction::Drop
        }) {
            Ok(token) => self.commit_timing_timer = Some((token, deadline)),
            Err(error) => {
                warn!(%error, "could not register commit-timing deadline");
                self.handle_commit_timing_wakeup(now);
            }
        }
    }
}

fn animation_fallback_count(resize: bool, opening: bool, closing: bool) -> u64 {
    u64::from(resize) + u64::from(opening) + u64::from(closing)
}

struct QueuedAction {
    action: input::Action,
    requested_at: Instant,
    lock_authority: input::LockAuthority,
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
