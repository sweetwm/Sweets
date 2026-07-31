use std::{
    env,
    ffi::{OsStr, OsString},
    path::PathBuf,
    process::ExitStatus,
    time::{Duration, Instant},
};

use tracing::{info, warn};

use super::{
    capabilities::SessionCapabilities,
    environment::ManagedEnvironment,
    process::{ProcessExit, ProcessLauncher, ProcessTag},
};

const SESSION_TARGET: &str = "sweets-session.target";
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);
const PORTAL_UNITS: [&str; 3] = [
    "xdg-desktop-portal.service",
    "xdg-desktop-portal-gtk.service",
    "xdg-desktop-portal-wlr.service",
];

pub(crate) struct SessionManager {
    phase: StartupPhase,
    dbus_update: Option<PathBuf>,
    systemctl: Option<PathBuf>,
    systemd_run: Option<PathBuf>,
    slice: String,
    startup_commands: Vec<sweets_config::DirectCommand>,
    managed_environment: ManagedEnvironment,
    helper_deadline: Option<Instant>,
    portal_refresh_ready: bool,
}

impl SessionManager {
    pub(crate) fn new(
        native_backend: bool,
        display: &OsStr,
        config: &sweets_config::Config,
        x11_display_available: bool,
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
        let managed_environment =
            ManagedEnvironment::load(real_session, config, x11_display_available);

        info!(
            real_session,
            activation_sync = capabilities.dbus_update.is_some(),
            systemd_user = systemctl.is_some(),
            startup_scopes = systemd_run.is_some(),
            stale_environment = managed_environment.stale().len(),
            "selected session integration capabilities"
        );
        Self {
            phase: StartupPhase::Pending,
            dbus_update: capabilities.dbus_update,
            systemctl,
            systemd_run,
            slice: session_slice_name(display),
            startup_commands: config.startup_commands().to_vec(),
            managed_environment,
            helper_deadline: None,
            portal_refresh_ready: false,
        }
    }

    pub(crate) fn tracked_environment(&self) -> &[String] {
        self.managed_environment.tracked()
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
        self.start_environment_cleanup(processes);
    }

    pub(crate) fn handle_exit(&mut self, exit: ProcessExit, processes: &mut ProcessLauncher) {
        match (self.phase, exit.tag) {
            (StartupPhase::Resetting, ProcessTag::SessionReset) => {
                self.helper_deadline = None;
                log_helper_result("stale session slice cleanup", exit);
                self.start_environment_cleanup(processes);
            }
            (StartupPhase::CleaningEnvironment, ProcessTag::EnvironmentCleanup) => {
                self.helper_deadline = None;
                log_helper_result("stale activation environment cleanup", exit);
                self.start_activation_sync(processes);
            }
            (StartupPhase::Syncing, ProcessTag::ActivationSync) => {
                self.helper_deadline = None;
                self.portal_refresh_ready = exit.status.as_ref().is_some_and(ExitStatus::success);
                log_helper_result("activation environment sync", exit);
                self.start_target(processes);
            }
            (StartupPhase::StartingTarget, ProcessTag::TargetStart) => {
                self.helper_deadline = None;
                log_helper_result("session target start", exit);
                self.start_portal_refresh(processes);
            }
            (StartupPhase::RefreshingPortals, ProcessTag::PortalRefresh) => {
                self.helper_deadline = None;
                log_helper_result("portal service refresh", exit);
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
            StartupPhase::CleaningEnvironment => (
                ProcessTag::EnvironmentCleanup,
                "stale activation environment cleanup",
            ),
            StartupPhase::Syncing => (ProcessTag::ActivationSync, "activation environment sync"),
            StartupPhase::StartingTarget => (ProcessTag::TargetStart, "session target start"),
            StartupPhase::RefreshingPortals => {
                (ProcessTag::PortalRefresh, "portal service refresh")
            }
            StartupPhase::Pending | StartupPhase::Running | StartupPhase::Stopped => {
                self.helper_deadline = None;
                return None;
            }
        };
        warn!(operation, "optional session helper timed out");
        processes.terminate_tag(tag);
        self.helper_deadline = None;
        match self.phase {
            StartupPhase::Resetting => self.start_environment_cleanup(processes),
            StartupPhase::CleaningEnvironment => self.start_activation_sync(processes),
            StartupPhase::Syncing => {
                self.portal_refresh_ready = false;
                self.start_target(processes);
            }
            StartupPhase::StartingTarget => self.start_portal_refresh(processes),
            StartupPhase::RefreshingPortals => self.start_commands(processes),
            StartupPhase::Pending | StartupPhase::Running | StartupPhase::Stopped => {}
        }
        self.helper_deadline
    }

    fn start_environment_cleanup(&mut self, processes: &mut ProcessLauncher) {
        if let Some(systemctl) = &self.systemctl
            && !self.managed_environment.stale().is_empty()
        {
            let mut arguments = vec![
                OsString::from("--user"),
                OsString::from("unset-environment"),
            ];
            arguments.extend(self.managed_environment.stale().iter().map(OsString::from));
            if processes.launch_helper(systemctl, &arguments, ProcessTag::EnvironmentCleanup) {
                self.phase = StartupPhase::CleaningEnvironment;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_activation_sync(processes);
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

    fn start_portal_refresh(&mut self, processes: &mut ProcessLauncher) {
        if self.portal_refresh_ready
            && let Some(systemctl) = &self.systemctl
        {
            self.portal_refresh_ready = false;
            let mut arguments = vec![OsString::from("--user"), OsString::from("try-restart")];
            arguments.extend(PORTAL_UNITS.map(OsString::from));
            if processes.launch_helper(systemctl, &arguments, ProcessTag::PortalRefresh) {
                self.phase = StartupPhase::RefreshingPortals;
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
    CleaningEnvironment,
    Syncing,
    StartingTarget,
    RefreshingPortals,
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
mod tests;
