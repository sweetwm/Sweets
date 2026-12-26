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
    inhibit::PowerKeyInhibitor,
    process::{ProcessExit, ProcessLauncher, ProcessTag},
};

mod activation;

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
    power_key: PowerKeyInhibitor,
    helper_deadline: Option<Instant>,
    portal_refresh_ready: bool,
    activation_refresh_pending: bool,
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
            power_key: PowerKeyInhibitor::new(capabilities.systemd_inhibit, real_session, config),
            helper_deadline: None,
            portal_refresh_ready: false,
            activation_refresh_pending: false,
        }
    }

    pub(crate) fn tracked_environment(&self) -> &[String] {
        self.managed_environment.tracked()
    }

    pub(crate) fn start(&mut self, processes: &mut ProcessLauncher) {
        if self.phase != StartupPhase::Pending {
            return;
        }
        self.power_key.start(processes);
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

    /// an accepted reload may hand the power key over or give it back
    pub(crate) fn replace_power_key(
        &mut self,
        config: &sweets_config::Config,
        processes: &mut ProcessLauncher,
    ) {
        self.power_key.replace(config, processes);
    }

    pub(crate) fn handle_exit(&mut self, exit: ProcessExit, processes: &mut ProcessLauncher) {
        if exit.tag == ProcessTag::PowerInhibit {
            self.power_key.handle_exit(exit.status);
            return;
        }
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
            (StartupPhase::CleaningActivation, ProcessTag::ActivationCleanup) => {
                self.helper_deadline = None;
                log_helper_result("activation environment cleanup", exit);
                self.start_activation_refresh(processes);
            }
            (StartupPhase::RefreshingActivation, ProcessTag::ActivationRefresh) => {
                self.helper_deadline = None;
                log_helper_result("activation environment refresh", exit);
                self.phase = StartupPhase::Running;
                self.start_pending_activation_refresh(processes);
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
            StartupPhase::CleaningActivation => (
                ProcessTag::ActivationCleanup,
                "activation environment cleanup",
            ),
            StartupPhase::RefreshingActivation => (
                ProcessTag::ActivationRefresh,
                "activation environment refresh",
            ),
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
            StartupPhase::CleaningActivation => self.start_activation_refresh(processes),
            StartupPhase::RefreshingActivation => {
                self.phase = StartupPhase::Running;
                self.start_pending_activation_refresh(processes);
            }
            StartupPhase::Pending | StartupPhase::Running | StartupPhase::Stopped => {}
        }
        self.helper_deadline
    }

    /// asks everything to stop. Until the returned time, the caller waits for the startup
    /// commands and keeps serving clients: an app may need a reply before it can exit
    pub(crate) fn begin_stop(&mut self, processes: &mut ProcessLauncher) -> Instant {
        // released before the bounded teardown, so the helper ends on its own
        // pipe rather than on a signal
        self.power_key.stop();
        if let Some(systemctl) = &self.systemctl {
            let mut arguments = vec![
                OsString::from("--user"),
                OsString::from("stop"),
                OsString::from(SESSION_TARGET),
            ];
            if self.systemd_run.is_some() {
                arguments.push(OsString::from(&self.slice));
            }
            if processes.run_helper_bounded(systemctl, &arguments, Duration::from_secs(2)) {
                processes.leave_scoped_startups_to_systemd();
            }
        }
        processes.terminate_portable_startups();
        // the same time as `TimeoutStopSec` gives a scope
        Instant::now() + Duration::from_secs(5)
    }

    pub(crate) fn finish_stop(&mut self, processes: &mut ProcessLauncher) {
        processes.shutdown_owned(Duration::from_millis(100));
        self.helper_deadline = None;
        self.activation_refresh_pending = false;
        self.phase = StartupPhase::Stopped;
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
        self.start_pending_activation_refresh(processes);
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
    CleaningActivation,
    RefreshingActivation,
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
