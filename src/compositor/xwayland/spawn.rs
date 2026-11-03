use std::{ffi::OsString, io, process::Stdio};

use calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use smithay::{
    reexports::wayland_server::{Client, DisplayHandle},
    xwayland::XWayland,
};
use tracing::{info, warn};

use super::{
    FailureCause, InternalXWaylandIdentity, RestartAttempt, State, XWaylandRuntime,
    supervisor::{FailureDisposition, PAUSED_RESTART_DELAY},
};

impl XWaylandRuntime {
    pub(in crate::compositor) fn start(
        display: &DisplayHandle,
        event_loop: &mut calloop::EventLoop<'static, State>,
        enabled: bool,
    ) -> Self {
        if !enabled {
            info!(
                state = "disabled",
                "XWayland runtime disabled by configuration"
            );
            return Self::disabled();
        }

        let mut runtime = Self::enabled();
        let _ = runtime.attempt_spawn(display, &event_loop.handle());
        runtime
    }

    pub(super) fn attempt_spawn(
        &mut self,
        display: &DisplayHandle,
        handle: &LoopHandle<'static, State>,
    ) -> RestartAttempt {
        if !self.enabled_at_start || self.lifecycle == sweets_ipc::XWaylandRuntimeState::Stopping {
            return RestartAttempt::Exhausted;
        }
        self.generation = self.generation.wrapping_add(1).max(1);
        let generation = self.generation;
        let preferred = self.preferred_display_number;
        let spawn = spawn_generation(display, handle, preferred, generation).or_else(|error| {
            if preferred.is_none() {
                return Err(error);
            }
            warn!(
                %error,
                display = preferred,
                generation,
                "previous X11 display could not be reclaimed; selecting another display"
            );
            spawn_generation(display, handle, None, generation)
        });
        let generation = match spawn {
            Ok(generation) => generation,
            Err(error) => {
                warn!(%error, generation, "could not start XWayland generation");
                return self.record_failure(handle, FailureCause::Spawn);
            }
        };

        let previous = self.preferred_display_number;
        self.stale_display |= previous.is_some_and(|display| display != generation.display_number);
        self.display_number = Some(generation.display_number);
        self.preferred_display_number = Some(generation.display_number);
        self.source_token = Some(generation.source_token);
        self.process_token = generation.process_token;
        self.client = Some(generation.client.clone());
        self.xwm_socket = None;
        self.failure_pending = None;
        self.retry_delay = None;
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Starting;
        info!(
            display = %format_args!(":{}", generation.display_number),
            generation = self.generation,
            state = "starting",
            "started rootless XWayland"
        );
        RestartAttempt::Started {
            previous_display: previous,
            display: generation.display_number,
            client: generation.client,
        }
    }

    pub(super) fn record_failure(
        &mut self,
        handle: &LoopHandle<'static, State>,
        cause: FailureCause,
    ) -> RestartAttempt {
        self.lifecycle = sweets_ipc::XWaylandRuntimeState::Backoff;
        match self.restart_policy.record_failure() {
            FailureDisposition::RestartAfter(delay) => {
                if !self.schedule_restart(handle, delay) {
                    return RestartAttempt::Exhausted;
                }
                warn!(
                    generation = self.generation,
                    cause = cause.label(),
                    delay_ms = delay.as_millis(),
                    state = "backoff",
                    "scheduled XWayland restart"
                );
                RestartAttempt::Scheduled
            }
            FailureDisposition::Exhausted => {
                self.lifecycle = sweets_ipc::XWaylandRuntimeState::Unavailable;
                self.retry_delay = None;
                warn!(
                    generation = self.generation,
                    cause = cause.label(),
                    state = "unavailable",
                    "XWayland reached the consecutive failure limit"
                );
                RestartAttempt::Exhausted
            }
        }
    }

    pub(super) fn defer_restart(&mut self, handle: &LoopHandle<'static, State>) -> RestartAttempt {
        if self.lifecycle == sweets_ipc::XWaylandRuntimeState::Backoff
            && self.schedule_restart(handle, PAUSED_RESTART_DELAY)
        {
            return RestartAttempt::Scheduled;
        }
        RestartAttempt::Exhausted
    }

    fn schedule_restart(
        &mut self,
        handle: &LoopHandle<'static, State>,
        delay: std::time::Duration,
    ) -> bool {
        if let Some(token) = self.restart_token.take() {
            handle.remove(token);
        }
        let generation = self.generation;
        let callback_handle = handle.clone();
        match handle.insert_source(Timer::from_duration(delay), move |_, _, state| {
            state.handle_xwayland_restart_timer(generation, &callback_handle);
            TimeoutAction::Drop
        }) {
            Ok(token) => {
                self.restart_token = Some(token);
                self.retry_delay = Some(delay);
                true
            }
            Err(error) => {
                self.lifecycle = sweets_ipc::XWaylandRuntimeState::Unavailable;
                self.retry_delay = None;
                warn!(%error, "could not register XWayland restart timer");
                false
            }
        }
    }
}

struct SpawnedGeneration {
    display_number: u32,
    source_token: calloop::RegistrationToken,
    process_token: Option<calloop::RegistrationToken>,
    client: Client,
}

fn spawn_generation(
    display: &DisplayHandle,
    handle: &LoopHandle<'static, State>,
    preferred_display: Option<u32>,
    generation: u64,
) -> io::Result<SpawnedGeneration> {
    #[cfg(target_os = "linux")]
    let children_before = super::process::direct_child_pids();
    let (source, client) = XWayland::spawn(
        display,
        preferred_display,
        std::iter::empty::<(OsString, OsString)>(),
        std::iter::empty::<OsString>(),
        true,
        Stdio::null(),
        Stdio::null(),
        |data| {
            data.insert_if_missing(|| InternalXWaylandIdentity { generation });
        },
    )?;
    #[cfg(target_os = "linux")]
    let process_pid = super::process::direct_child_pids()
        .difference(&children_before)
        .next()
        .copied();
    let display_number = source.display_number();
    let callback_handle = handle.clone();
    let source_token = handle
        .insert_source(source, move |event, _, state| {
            state.handle_xwayland_event(event, generation, &callback_handle);
        })
        .map_err(|error| io::Error::other(error.to_string()))?;
    #[cfg(target_os = "linux")]
    let process_token = super::process::monitor_process(handle, process_pid, generation);
    #[cfg(target_os = "freebsd")]
    let process_token = None;
    #[cfg(target_os = "linux")]
    tracing::debug!(?process_pid, generation, "monitoring direct XWayland child");
    Ok(SpawnedGeneration {
        display_number,
        source_token,
        process_token,
        client,
    })
}
