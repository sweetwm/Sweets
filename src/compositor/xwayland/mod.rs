use std::{ffi::OsString, os::unix::net::UnixStream};

use calloop::{LoopHandle, RegistrationToken, timer::Timer};
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use tracing::{info, warn};

use super::State;

mod diagnostics;
mod handlers;
mod icon;
mod lifecycle;
mod process;
mod selection;
mod spawn;
mod supervisor;
mod xwm;

use supervisor::{RestartPolicy, STABLE_GENERATION_AGE};

/// marks the one Wayland client created for Sweets' current XWayland process.
#[derive(Debug)]
pub(crate) struct InternalXWaylandIdentity {
    generation: u64,
}

impl InternalXWaylandIdentity {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}

pub(super) struct XWaylandRuntime {
    lifecycle: sweets_ipc::XWaylandRuntimeState,
    enabled_at_start: bool,
    display_number: Option<u32>,
    preferred_display_number: Option<u32>,
    generation: u64,
    source_token: Option<RegistrationToken>,
    xwm_token: Option<RegistrationToken>,
    process_token: Option<RegistrationToken>,
    process: Option<process::ChildProcess>,
    restart_token: Option<RegistrationToken>,
    retry_delay: Option<std::time::Duration>,
    stable_token: Option<RegistrationToken>,
    client: Option<Client>,
    xwm_socket: Option<UnixStream>,
    failure_pending: Option<(u64, FailureCause)>,
    restart_policy: RestartPolicy,
    stale_display: bool,
    icon_reader: Option<icon::X11IconReader>,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FailureCause {
    Spawn,
    Startup,
    #[cfg(target_os = "linux")]
    ProcessExit,
    WaylandDisconnect,
    XwmDisconnect,
}

impl FailureCause {
    fn label(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Startup => "startup",
            #[cfg(target_os = "linux")]
            Self::ProcessExit => "process_exit",
            Self::WaylandDisconnect => "wayland_disconnect",
            Self::XwmDisconnect => "xwm_disconnect",
        }
    }
}

pub(super) enum RestartAttempt {
    Started {
        previous_display: Option<u32>,
        display: u32,
        client: Client,
    },
    Scheduled,
    Exhausted,
}

impl XWaylandRuntime {
    pub(super) fn wayland_client(&self) -> Option<Client> {
        self.client.clone()
    }

    pub(super) fn display_environment(&self) -> Option<OsString> {
        self.display_number
            .map(|number| OsString::from(format!(":{number}")))
    }

    fn ready(&mut self, socket: UnixStream, display_number: u32) {
        if self.display_number != Some(display_number) {
            warn!(
                selected = ?self.display_number,
                ready = display_number,
                "XWayland reported a different display than the reserved display"
            );
            self.display_number = Some(display_number);
        }
        self.xwm_socket = Some(socket);
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::ReadyToStartXwm;
        info!(
            display = %format_args!(":{display_number}"),
            generation = self.generation,
            state = "ready_to_start_xwm",
            "rootless XWayland is ready; X11 mapping remains disabled"
        );
    }

    fn take_xwm_startup(&mut self) -> Option<(UnixStream, Client)> {
        Some((self.xwm_socket.take()?, self.client.clone()?))
    }

    fn xwm_started(&mut self, handle: &LoopHandle<'static, State>) {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Ready;
        if let Some(token) = self.stable_token.take() {
            handle.remove(token);
        }
        let generation = self.generation;
        let token = handle.insert_source(
            Timer::from_duration(STABLE_GENERATION_AGE),
            move |_, _, state| {
                state.xwayland.mark_stable(generation);
                calloop::timer::TimeoutAction::Drop
            },
        );
        match token {
            Ok(token) => self.stable_token = Some(token),
            Err(error) => warn!(%error, generation, "could not register XWayland stability timer"),
        }
    }

    pub(super) fn xwm_disconnected(&mut self) {
        self.request_failure(FailureCause::XwmDisconnect);
    }

    pub(super) fn take_failure_pending(&mut self) -> Option<(u64, FailureCause)> {
        self.failure_pending.take()
    }

    pub(super) fn lost_wayland_client(&self, display: &DisplayHandle) -> bool {
        if !matches!(
            self.lifecycle,
            sweets_ipc::XWaylandRuntimeState::Starting
                | sweets_ipc::XWaylandRuntimeState::ReadyToStartXwm
                | sweets_ipc::XWaylandRuntimeState::Ready
        ) {
            return false;
        }
        self.client
            .as_ref()
            .is_some_and(|client| client.get_credentials(display).is_err())
    }

    pub(super) fn request_failure(&mut self, cause: FailureCause) {
        if matches!(
            self.lifecycle,
            sweets_ipc::XWaylandRuntimeState::Starting
                | sweets_ipc::XWaylandRuntimeState::ReadyToStartXwm
                | sweets_ipc::XWaylandRuntimeState::Ready
        ) {
            self.failure_pending.get_or_insert((self.generation, cause));
        }
    }

    pub(super) fn begin_failure(
        &mut self,
        generation: u64,
        handle: &LoopHandle<'static, State>,
    ) -> Option<Client> {
        if generation != self.generation
            || !matches!(
                self.lifecycle,
                sweets_ipc::XWaylandRuntimeState::Starting
                    | sweets_ipc::XWaylandRuntimeState::ReadyToStartXwm
                    | sweets_ipc::XWaylandRuntimeState::Ready
            )
        {
            return None;
        }
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Backoff;
        self.display_number = None;
        self.failure_pending = None;
        if let Some(token) = self.stable_token.take() {
            handle.remove(token);
        }
        self.client.clone()
    }

    pub(super) fn finish_failure(&mut self, handle: &LoopHandle<'static, State>) {
        self.xwm_socket = None;
        self.client = None;
        self.remove_generation_sources(handle);
    }

    pub(super) fn stop(&mut self, handle: &LoopHandle<'static, State>, display: &DisplayHandle) {
        if !self.enabled_at_start || self.lifecycle == sweets_ipc::XWaylandRuntimeState::Stopping {
            return;
        }
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Stopping;
        self.retry_delay = None;
        info!(
            generation = self.generation,
            state = "stopping",
            "stopping XWayland"
        );
        self.xwm_socket = None;
        self.remove_xwm_sources(handle);
        if let (Some(process), Some(client)) = (self.process.take(), self.client.as_ref()) {
            if let Err(error) = process.terminate(client, display) {
                warn!(%error, generation = self.generation, "XWayland graceful shutdown failed");
            }
        }
        self.client = None;
        self.display_number = None;
        self.failure_pending = None;
        self.remove_generation_sources(handle);
        if let Some(token) = self.restart_token.take() {
            handle.remove(token);
        }
        if let Some(token) = self.stable_token.take() {
            handle.remove(token);
        }
    }

    fn remove_xwm_sources(&mut self, handle: &LoopHandle<'static, State>) {
        if let Some(reader) = self.icon_reader.take() {
            reader.remove(handle);
        }
        if let Some(token) = self.xwm_token.take() {
            handle.remove(token);
        }
    }

    fn remove_generation_sources(&mut self, handle: &LoopHandle<'static, State>) {
        self.remove_xwm_sources(handle);
        self.process = None;
        if let Some(token) = self.source_token.take() {
            handle.remove(token);
        }
        if let Some(token) = self.process_token.take() {
            handle.remove(token);
        }
    }

    fn mark_stable(&mut self, generation: u64) {
        if generation != self.generation
            || self.lifecycle != sweets_ipc::XWaylandRuntimeState::Ready
        {
            return;
        }
        self.stable_token = None;
        self.restart_policy.mark_stable();
        info!(
            generation,
            "XWayland generation reached the stable interval"
        );
    }

    fn disabled() -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Disabled,
            enabled_at_start: false,
            display_number: None,
            preferred_display_number: None,
            generation: 0,
            source_token: None,
            xwm_token: None,
            process_token: None,
            process: None,
            restart_token: None,
            retry_delay: None,
            stable_token: None,
            client: None,
            xwm_socket: None,
            failure_pending: None,
            restart_policy: RestartPolicy::default(),
            stale_display: false,
            icon_reader: None,
        }
    }

    fn enabled() -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Backoff,
            enabled_at_start: true,
            ..Self::disabled()
        }
    }
}
