use std::ffi::OsString;

use super::{ProcessLauncher, ProcessTag, SessionManager, StartupPhase};

impl SessionManager {
    pub(super) fn start_environment_cleanup(&mut self, processes: &mut ProcessLauncher) {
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

    pub(crate) fn refresh_activation_environment(&mut self, processes: &mut ProcessLauncher) {
        self.activation_refresh_pending = true;
        self.start_pending_activation_refresh(processes);
    }

    pub(super) fn start_activation_sync(&mut self, processes: &mut ProcessLauncher) {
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

    pub(super) fn start_pending_activation_refresh(&mut self, processes: &mut ProcessLauncher) {
        if self.phase != StartupPhase::Running || !self.activation_refresh_pending {
            return;
        }
        self.activation_refresh_pending = false;
        let Some(dbus_update) = &self.dbus_update else {
            return;
        };
        let mut arguments = Vec::new();
        if self.systemctl.is_some() {
            arguments.push(OsString::from("--systemd"));
        }
        arguments.extend(processes.activation_environment());
        if processes.launch_helper(dbus_update, &arguments, ProcessTag::ActivationRefresh) {
            self.phase = StartupPhase::RefreshingActivation;
            self.arm_helper_timeout();
        }
    }
}
