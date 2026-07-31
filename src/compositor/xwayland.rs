use std::{ffi::OsString, os::unix::net::UnixStream, process::Stdio};

use calloop::{LoopHandle, RegistrationToken};
use smithay::{
    reexports::wayland_server::{Client, DisplayHandle},
    xwayland::{XWayland, XWaylandEvent},
};
use tracing::{info, warn};

use super::RuntimeState;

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
    client: Option<Client>,
    xwm_socket: Option<UnixStream>,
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
            client: Some(client),
            xwm_socket: None,
        }
    }

    pub(super) fn has_spawned_client(&self) -> bool {
        self.client.is_some()
    }

    pub(super) fn display_environment(&self) -> Option<OsString> {
        self.display_number
            .map(|number| OsString::from(format!(":{number}")))
    }

    pub(super) fn snapshot(&self, configured_enabled: bool) -> sweets_ipc::XWaylandSnapshot {
        sweets_ipc::XWaylandSnapshot {
            lifecycle: self.lifecycle,
            display: self.display_number.map(|number| format!(":{number}")),
            generation: self.generation,
            restart_required: configured_enabled != self.enabled_at_start,
            windows: 0,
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
    }

    fn disabled() -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Disabled,
            enabled_at_start: false,
            display_number: None,
            generation: 0,
            source_token: None,
            client: None,
            xwm_socket: None,
        }
    }

    fn unavailable(enabled_at_start: bool, generation: u64) -> Self {
        Self {
            lifecycle: sweets_ipc::XWaylandRuntimeState::Unavailable,
            enabled_at_start,
            display_number: None,
            generation,
            source_token: None,
            client: None,
            xwm_socket: None,
        }
    }
}

impl RuntimeState {
    fn handle_xwayland_event(
        &mut self,
        event: XWaylandEvent,
        handle: &LoopHandle<'static, RuntimeState>,
    ) {
        match event {
            XWaylandEvent::Ready {
                x11_socket,
                display_number,
            } => self.xwayland.ready(x11_socket, display_number),
            XWaylandEvent::Error => {
                self.processes.replace_x11_display(None);
                self.xwayland.failed(handle);
            }
        }
    }
}
