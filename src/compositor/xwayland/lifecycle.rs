use calloop::LoopHandle;
use smithay::xwayland::XWaylandEvent;
use tracing::{info, warn};

use super::{FailureCause, RestartAttempt, State};

impl State {
    #[cfg(target_os = "linux")]
    pub(super) fn handle_xwayland_process_exit(
        &mut self,
        generation: u64,
        handle: &LoopHandle<'static, State>,
    ) {
        if generation == self.xwayland.generation {
            self.xwayland.process_token = None;
        }
        self.handle_xwayland_failure(FailureCause::ProcessExit, generation, handle);
    }

    pub(super) fn handle_xwayland_event(
        &mut self,
        event: XWaylandEvent,
        generation: u64,
        handle: &LoopHandle<'static, State>,
    ) {
        if generation != self.xwayland.generation
            || self.xwayland.lifecycle != sweets_ipc::XWaylandRuntimeState::Starting
        {
            return;
        }
        match event {
            XWaylandEvent::Ready {
                x11_socket,
                display_number,
            } => {
                self.xwayland.ready(x11_socket, display_number);
                let Some((socket, client)) = self.xwayland.take_xwm_startup() else {
                    warn!(
                        generation,
                        "XWayland ready event lost its exact client or XWM socket"
                    );
                    self.handle_xwayland_failure(FailureCause::Startup, generation, handle);
                    return;
                };
                self.prepare_x11_client(&client);
                match smithay::xwayland::X11Wm::start_wm(
                    handle.clone(),
                    &self.display_handle,
                    socket,
                    client,
                ) {
                    Ok(xwm) => {
                        self.install_xwm(xwm);
                        self.xwayland.icon_reader =
                            super::icon::X11IconReader::connect(display_number, handle);
                        self.xwayland.xwm_started(handle);
                        info!(
                            display = %format_args!(":{display_number}"),
                            generation,
                            "XWayland XWM is ready for managed X11 windows"
                        );
                    }
                    Err(error) => {
                        warn!(%error, generation, "failed to start the XWayland window manager");
                        self.handle_xwayland_failure(FailureCause::Startup, generation, handle);
                    }
                }
            }
            XWaylandEvent::Error => {
                self.handle_xwayland_failure(FailureCause::Startup, generation, handle);
            }
        }
    }

    pub(super) fn handle_xwayland_restart_timer(
        &mut self,
        generation: u64,
        handle: &LoopHandle<'static, State>,
    ) {
        if generation != self.xwayland.generation
            || self.xwayland.lifecycle != sweets_ipc::XWaylandRuntimeState::Backoff
        {
            return;
        }
        self.xwayland.restart_token = None;
        self.xwayland.retry_delay = None;
        if self.shutdown_requested {
            return;
        }
        if !self.backend.rendering_active() {
            let attempt = self.xwayland.defer_restart(handle);
            self.apply_xwayland_restart_attempt(attempt, handle);
            return;
        }
        let display = self.display_handle.clone();
        let attempt = self.xwayland.attempt_spawn(&display, handle);
        self.apply_xwayland_restart_attempt(attempt, handle);
    }

    pub(in crate::compositor) fn handle_pending_xwayland_failure(
        &mut self,
        handle: &LoopHandle<'static, State>,
    ) {
        if let Some((generation, cause)) = self.xwayland.take_failure_pending() {
            self.handle_xwayland_failure(cause, generation, handle);
            return;
        }
        if self.xwayland.lost_wayland_client(&self.display_handle) {
            let generation = self.xwayland.generation;
            self.handle_xwayland_failure(FailureCause::WaylandDisconnect, generation, handle);
        }
    }

    fn handle_xwayland_failure(
        &mut self,
        cause: FailureCause,
        generation: u64,
        handle: &LoopHandle<'static, State>,
    ) {
        let Some(client) = self.xwayland.begin_failure(generation, handle) else {
            return;
        };
        warn!(
            generation,
            cause = cause.label(),
            "XWayland generation failed; removing X11 state"
        );
        self.x11_runtime_failed(&client);
        self.replace_xwayland_client(None);
        self.release_resize_transaction_blockers();
        self.xwayland.finish_failure(handle);
        let attempt = self.xwayland.record_failure(handle, cause);
        self.apply_xwayland_restart_attempt(attempt, handle);
    }

    fn apply_xwayland_restart_attempt(
        &mut self,
        attempt: RestartAttempt,
        handle: &LoopHandle<'static, State>,
    ) {
        match attempt {
            RestartAttempt::Started {
                previous_display,
                display: display_number,
                client,
            } => {
                self.replace_xwayland_client(Some(client));
                self.processes
                    .replace_x11_display(Some(format!(":{display_number}").into()));
                if previous_display != Some(display_number) {
                    let runtime = &mut **self;
                    runtime
                        .session
                        .refresh_activation_environment(&mut runtime.processes);
                    self.ensure_session_timer(handle);
                    if let Some(previous) = previous_display {
                        warn!(
                            previous = %format_args!(":{previous}"),
                            current = %format_args!(":{display_number}"),
                            "XWayland restarted on a different display; existing processes retain the stale value"
                        );
                    }
                }
            }
            RestartAttempt::Scheduled => {}
            RestartAttempt::Exhausted => {
                self.processes.replace_x11_display(None);
                let runtime = &mut **self;
                runtime
                    .session
                    .refresh_activation_environment(&mut runtime.processes);
                self.ensure_session_timer(handle);
            }
        }
    }
}
