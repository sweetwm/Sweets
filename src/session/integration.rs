use std::{
    env,
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::{Duration, Instant},
};

use tracing::{info, warn};

use super::{
    capabilities::SessionCapabilities,
    process::{ProcessExit, ProcessLauncher, ProcessTag},
};

const SESSION_TARGET: &str = "sweets-session.target";
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct SessionManager {
    phase: StartupPhase,
    dbus_update: Option<PathBuf>,
    systemctl: Option<PathBuf>,
    systemd_run: Option<PathBuf>,
    slice: String,
    startup_commands: Vec<sweets_config::DirectCommand>,
    helper_deadline: Option<Instant>,
}

impl SessionManager {
    pub(crate) fn new(
        native_backend: bool,
        display: &OsStr,
        config: &sweets_config::Config,
    ) -> Self {
        let real_session =
            native_backend && env::var_os("SWEETS_SESSION").as_deref() == Some(OsStr::new("1"));
        let capabilities = real_session
            .then(SessionCapabilities::detect)
            .unwrap_or_default();
        let systemctl = capabilities
            .systemd_user
            .then_some(capabilities.systemctl)
            .flatten();
        let systemd_run = systemctl
            .as_ref()
            .and(capabilities.systemd_run.as_ref())
            .cloned();

        info!(
            real_session,
            activation_sync = capabilities.dbus_update.is_some(),
            systemd_user = systemctl.is_some(),
            startup_scopes = systemd_run.is_some(),
            "selected session integration capabilities"
        );
        Self {
            phase: StartupPhase::Pending,
            dbus_update: capabilities.dbus_update,
            systemctl,
            systemd_run,
            slice: session_slice_name(display),
            startup_commands: config.startup_commands().to_vec(),
            helper_deadline: None,
        }
    }

    pub(crate) fn start(&mut self, processes: &mut ProcessLauncher) {
        if self.phase != StartupPhase::Pending {
            return;
        }
        if let Some(systemctl) = self
            .systemctl
            .as_ref()
            .filter(|_| self.systemd_run.is_some())
        {
            let arguments = [
                OsString::from("--user"),
                OsString::from("stop"),
                OsString::from(&self.slice),
            ];
            if processes.launch_helper(systemctl, &arguments, ProcessTag::SessionReset) {
                self.phase = StartupPhase::Resetting;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_activation_sync(processes);
    }

    pub(crate) fn handle_exit(&mut self, exit: ProcessExit, processes: &mut ProcessLauncher) {
        match (self.phase, exit.tag) {
            (StartupPhase::Resetting, ProcessTag::SessionReset) => {
                self.helper_deadline = None;
                log_helper_result("stale session slice cleanup", exit);
                self.start_activation_sync(processes);
            }
            (StartupPhase::Syncing, ProcessTag::ActivationSync) => {
                self.helper_deadline = None;
                log_helper_result("activation environment sync", exit);
                self.start_target(processes);
            }
            (StartupPhase::StartingTarget, ProcessTag::TargetStart) => {
                self.helper_deadline = None;
                log_helper_result("session target start", exit);
                self.start_commands(processes);
            }
            _ => {}
        }
    }

    pub(crate) fn handle_timeout(
        &mut self,
        now: Instant,
        processes: &mut ProcessLauncher,
    ) -> Option<Instant> {
        let deadline = self.helper_deadline?;
        if now < deadline {
            return Some(deadline);
        }

        let (tag, operation) = match self.phase {
            StartupPhase::Resetting => (ProcessTag::SessionReset, "stale session slice cleanup"),
            StartupPhase::Syncing => (ProcessTag::ActivationSync, "activation environment sync"),
            StartupPhase::StartingTarget => (ProcessTag::TargetStart, "session target start"),
            StartupPhase::Pending | StartupPhase::Running | StartupPhase::Stopped => {
                self.helper_deadline = None;
                return None;
            }
        };
        warn!(operation, "optional session helper timed out");
        processes.terminate_tag(tag);
        self.helper_deadline = None;
        match self.phase {
            StartupPhase::Resetting => self.start_activation_sync(processes),
            StartupPhase::Syncing => self.start_target(processes),
            StartupPhase::StartingTarget => self.start_commands(processes),
            StartupPhase::Pending | StartupPhase::Running | StartupPhase::Stopped => {}
        }
        self.helper_deadline
    }

    pub(crate) fn stop(&mut self, processes: &mut ProcessLauncher) {
        if let Some(systemctl) = &self.systemctl {
            let mut arguments = vec![
                OsString::from("--user"),
                OsString::from("stop"),
                OsString::from(SESSION_TARGET),
            ];
            if self.systemd_run.is_some() {
                arguments.push(OsString::from(&self.slice));
            }
            processes.run_helper_bounded(systemctl, &arguments, Duration::from_secs(2));
        }
        processes.shutdown_owned(Duration::from_millis(500), Duration::from_millis(100));
        self.helper_deadline = None;
        self.phase = StartupPhase::Stopped;
    }

    fn start_activation_sync(&mut self, processes: &mut ProcessLauncher) {
        if let Some(dbus_update) = &self.dbus_update {
            let mut arguments = Vec::new();
            if self.systemctl.is_some() {
                arguments.push(OsString::from("--systemd"));
            }
            arguments.extend(processes.activation_environment());
            if processes.launch_helper(dbus_update, &arguments, ProcessTag::ActivationSync) {
                self.phase = StartupPhase::Syncing;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_target(processes);
    }

    fn start_target(&mut self, processes: &mut ProcessLauncher) {
        if let Some(systemctl) = &self.systemctl {
            let arguments = [
                OsString::from("--user"),
                OsString::from("start"),
                OsString::from(SESSION_TARGET),
            ];
            if processes.launch_helper(systemctl, &arguments, ProcessTag::TargetStart) {
                self.phase = StartupPhase::StartingTarget;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_commands(processes);
    }

    fn start_commands(&mut self, processes: &mut ProcessLauncher) {
        info!(
            count = self.startup_commands.len(),
            scoped = self.systemd_run.is_some(),
            "launching configured startup commands"
        );
        for command in &self.startup_commands {
            if let Some(systemd_run) = &self.systemd_run {
                processes.launch_scoped_startup(systemd_run, &self.slice, command);
            } else {
                processes.launch_portable_startup(command);
            }
        }
        self.phase = StartupPhase::Running;
    }

    fn arm_helper_timeout(&mut self) {
        self.helper_deadline = Instant::now().checked_add(HELPER_TIMEOUT);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StartupPhase {
    Pending,
    Resetting,
    Syncing,
    StartingTarget,
    Running,
    Stopped,
}

fn session_slice_name(display: &OsStr) -> String {
    let display = display.to_string_lossy();
    let safe: String = display
        .chars()
        .take(63)
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect();
    format!("sweets-session-{safe}.slice")
}

fn log_helper_result(operation: &str, exit: ProcessExit) {
    match exit.status {
        Some(status) if status.success() => info!(operation, "session helper completed"),
        Some(status) => warn!(operation, %status, "optional session helper failed"),
        None => warn!(operation, "optional session helper could not be reaped"),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::{OsStr, OsString},
        path::Path,
        time::{Duration, Instant},
    };

    use super::{ProcessLauncher, ProcessTag, SessionManager, StartupPhase, session_slice_name};

    #[test]
    fn slice_name_is_display_specific_and_unit_safe() {
        assert_eq!(
            session_slice_name(OsStr::new("wayland-7/seat.1")),
            "sweets-session-wayland_7_seat_1.slice"
        );
    }

    #[test]
    fn timed_out_optional_helper_advances_to_startup() {
        let mut processes = ProcessLauncher::new(OsString::from("wayland-test"), &[]);
        assert!(processes.launch_helper(
            Path::new("/usr/bin/sleep"),
            &[OsString::from("30")],
            ProcessTag::SessionReset,
        ));
        let mut manager = SessionManager {
            phase: StartupPhase::Resetting,
            dbus_update: None,
            systemctl: None,
            systemd_run: None,
            slice: String::from("sweets-session-wayland_test.slice"),
            startup_commands: Vec::new(),
            helper_deadline: Some(Instant::now()),
        };

        let next =
            manager.handle_timeout(Instant::now() + Duration::from_millis(1), &mut processes);
        assert!(next.is_none());
        assert_eq!(manager.phase, StartupPhase::Running);
        processes.shutdown_owned(Duration::ZERO, Duration::from_millis(100));
    }
}
