use std::{collections::BTreeSet, ffi::OsString};

use sweets_session::STALE_SESSION_NAMES;

use super::{ProcessLauncher, ProcessTag, SessionManager, StartupPhase};

impl SessionManager {
    pub(super) fn start_environment_cleanup(&mut self, processes: &mut ProcessLauncher) {
        if let Some(systemctl) = &self.systemctl {
            let mut arguments = vec![
                OsString::from("--user"),
                OsString::from("unset-environment"),
            ];
            arguments.extend(self.stale_environment_names(processes));
            if processes.launch_helper(systemctl, &arguments, ProcessTag::EnvironmentCleanup) {
                self.phase = StartupPhase::CleaningEnvironment;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_activation_sync(processes);
    }

    pub(super) fn stale_environment_names(&self, processes: &ProcessLauncher) -> Vec<OsString> {
        let mut names = STALE_SESSION_NAMES
            .iter()
            .map(|name| OsString::from(*name))
            .collect::<BTreeSet<_>>();
        names.extend(self.managed_environment.stale().iter().map(OsString::from));
        names.extend(processes.activation_unset_names());
        names.into_iter().collect()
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
        let removed = processes.activation_unset_names();
        if !removed.is_empty()
            && let Some(systemctl) = &self.systemctl
        {
            let mut arguments = vec![
                OsString::from("--user"),
                OsString::from("unset-environment"),
            ];
            arguments.extend(removed);
            if processes.launch_helper(systemctl, &arguments, ProcessTag::ActivationCleanup) {
                self.phase = StartupPhase::CleaningActivation;
                self.arm_helper_timeout();
                return;
            }
        }
        self.start_activation_refresh(processes);
    }

    pub(super) fn start_activation_refresh(&mut self, processes: &mut ProcessLauncher) {
        let Some(dbus_update) = &self.dbus_update else {
            self.phase = StartupPhase::Running;
            self.start_pending_activation_refresh(processes);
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
        } else {
            self.phase = StartupPhase::Running;
            self.start_pending_activation_refresh(processes);
        }
    }
}
