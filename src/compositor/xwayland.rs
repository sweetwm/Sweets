use std::{ffi::OsString, os::unix::net::UnixStream, process::Stdio};

use calloop::{Interest, LoopHandle, Mode, PostAction, RegistrationToken, generic::Generic};
use smithay::{
    reexports::wayland_server::{Client, DisplayHandle},
    xwayland::XWayland,
};
use tracing::{debug, info, warn};

use super::RuntimeState;

mod handlers;
mod lifecycle;
mod selection;
mod xdnd;

use lifecycle::direct_child_pids;

/// Marks the one Wayland client created for Sweets' current XWayland process.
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
    generation: u64,
    source_token: Option<RegistrationToken>,
    process_token: Option<RegistrationToken>,
    client: Option<Client>,
    xwm_socket: Option<UnixStream>,
    cleanup_pending: bool,
}

impl XWaylandRuntime {
    pub(super) fn start(
        display: &DisplayHandle,
        event_loop: &mut calloop::EventLoop<'static, RuntimeState>,
        enabled: bool,
    ) -> Self {
        if !enabled {
            info!(
                state = "disabled",
                "XWayland runtime disabled by configuration"
            );
            return Self::disabled();
        }

        let generation = 1;
        let children_before = direct_child_pids();
        let spawn = XWayland::spawn(
            display,
            None,
            std::iter::empty::<(OsString, OsString)>(),
            true,
            Stdio::null(),
            Stdio::null(),
            |data| {
                data.insert_if_missing(|| InternalXWaylandIdentity { generation });
            },
        );
        let (source, client) = match spawn {
            Ok(instance) => instance,
            Err(error) => {
                warn!(%error, "XWayland unavailable; continuing as a native Wayland compositor");
                return Self::unavailable(true, generation);
            }
        };
        let process_pid = direct_child_pids()
            .difference(&children_before)
            .next()
            .copied();
        debug!(
            ?process_pid,
            "resolved direct XWayland child for lifecycle monitoring"
        );
        let display_number = source.display_number();
        let handle = event_loop.handle();
        let callback_handle = handle.clone();
        let token = match handle.insert_source(source, move |event, _, state| {
            state.handle_xwayland_event(event, &callback_handle);
        }) {
            Ok(token) => token,
            Err(error) => {
                warn!(%error, "XWayland event source could not be registered");
                return Self::unavailable(true, generation);
            }
        };
        let process_token = process_pid.and_then(|pid| {
            let pid = rustix::process::Pid::from_raw(pid)?;
            let pidfd = match rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::NONBLOCK)
            {
                Ok(pidfd) => pidfd,
                Err(error) => {
                    warn!(%error, pid = pid.as_raw_nonzero().get(), "could not monitor XWayland with pidfd");
                    return None;
                }
            };
            let process_handle = handle.clone();
            match handle.insert_source(
                Generic::new(pidfd, Interest::READ, Mode::Level),
                move |_, _, state| {
                    state.handle_xwayland_process_exit(&process_handle);
                    Ok(PostAction::Remove)
                },
            ) {
                Ok(token) => Some(token),
                Err(error) => {
                    warn!(%error, pid = pid.as_raw_nonzero().get(), "could not register XWayland pidfd");
                    None
                }
            }
        });
        info!(
            display = %format_args!(":{display_number}"),
            generation,
            state = "starting",
            "started rootless XWayland"
        );
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Starting,
            enabled_at_start: true,
            display_number: Some(display_number),
            generation,
            source_token: Some(token),
            process_token,
            client: Some(client),
            xwm_socket: None,
            cleanup_pending: false,
        }
    }

    pub(super) fn wayland_client(&self) -> Option<Client> {
        self.client.clone()
    }

    pub(super) fn display_environment(&self) -> Option<OsString> {
        self.display_number
            .map(|number| OsString::from(format!(":{number}")))
    }

    pub(super) fn snapshot(
        &self,
        configured_enabled: bool,
        windows: usize,
    ) -> sweets_ipc::XWaylandSnapshot {
        sweets_ipc::XWaylandSnapshot {
            lifecycle: self.lifecycle,
            display: self.display_number.map(|number| format!(":{number}")),
            generation: self.generation,
            restart_required: configured_enabled != self.enabled_at_start,
            windows: u16::try_from(windows).unwrap_or(u16::MAX),
        }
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

    fn xwm_started(&mut self) {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Ready;
    }

    pub(super) fn xwm_disconnected(&mut self) {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Backoff;
        self.cleanup_pending = true;
    }

    pub(super) fn take_cleanup_pending(&mut self) -> bool {
        std::mem::take(&mut self.cleanup_pending)
    }

    pub(super) fn lost_wayland_client(&self, display: &DisplayHandle) -> bool {
        if self.lifecycle != sweets_ipc::XWaylandRuntimeState::Ready {
            return false;
        }
        self.client
            .as_ref()
            .is_some_and(|client| client.get_credentials(display).is_err())
    }

    fn failed(&mut self, handle: &LoopHandle<'static, RuntimeState>) {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Backoff;
        warn!(
            generation = self.generation,
            state = "backoff",
            "XWayland exited during startup; automatic restart is deferred to a later"
        );
        self.remove_source(handle);
        self.client = None;
        self.xwm_socket = None;
        self.display_number = None;
        self.cleanup_pending = false;
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Unavailable;
    }

    pub(super) fn crashed(&mut self, handle: &LoopHandle<'static, RuntimeState>) {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Backoff;
        self.client = None;
        self.xwm_socket = None;
        self.display_number = None;
        self.remove_source(handle);
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Unavailable;
    }

    pub(super) fn stop(&mut self, handle: &LoopHandle<'static, RuntimeState>) {
        if self.source_token.is_none() && self.client.is_none() {
            return;
        }
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Stopping;
        info!(
            generation = self.generation,
            state = "stopping",
            "stopping XWayland"
        );
        self.xwm_socket = None;
        self.client = None;
        self.remove_source(handle);
    }

    fn remove_source(&mut self, handle: &LoopHandle<'static, RuntimeState>) {
        if let Some(token) = self.source_token.take() {
            handle.remove(token);
        }
        if let Some(token) = self.process_token.take() {
            handle.remove(token);
        }
    }

    fn disabled() -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Disabled,
            enabled_at_start: false,
            display_number: None,
            generation: 0,
            source_token: None,
            process_token: None,
            client: None,
            xwm_socket: None,
            cleanup_pending: false,
        }
    }

    fn unavailable(enabled_at_start: bool, generation: u64) -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Unavailable,
            enabled_at_start,
            display_number: None,
            generation,
            source_token: None,
            process_token: None,
            client: None,
            xwm_socket: None,
            cleanup_pending: false,
        }
    }
}
