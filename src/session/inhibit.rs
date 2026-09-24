//! who owns the power key: logind, or a Sweets binding.

use std::{
    ffi::OsString,
    path::PathBuf,
    process::{ChildStdin, ExitStatus},
};

use sweets_config::{Config, PowerKey};
use tracing::{info, warn};

use super::process::{ProcessLauncher, ProcessTag};

/// holds a logind handle-power-key block for as long as the configuration
/// asks for one
pub(super) struct PowerKeyInhibitor {
    systemd_inhibit: Option<PathBuf>,
    real_session: bool,
    policy: PowerKey,
    bound: bool,
    hold: Option<ChildStdin>,
}

impl PowerKeyInhibitor {
    pub(super) fn new(
        systemd_inhibit: Option<PathBuf>,
        real_session: bool,
        config: &Config,
    ) -> Self {
        Self {
            systemd_inhibit,
            real_session,
            policy: config.general().power_key(),
            bound: config.binds_power_key(),
            hold: None,
        }
    }

    pub(super) fn start(&mut self, processes: &mut ProcessLauncher) {
        self.apply(processes);
    }

    /// an accepted reload. The warning depends on whether a binding still
    /// names the key, so this guards on both inputs rather than on the policy
    pub(super) fn replace(&mut self, config: &Config, processes: &mut ProcessLauncher) {
        let policy = config.general().power_key();
        let bound = config.binds_power_key();
        if policy == self.policy && bound == self.bound {
            return;
        }
        self.policy = policy;
        self.bound = bound;
        self.apply(processes);
    }

    pub(super) fn stop(&mut self) {
        self.release("the session is shutting down");
    }

    /// the helper ended. Losing it while the policy still wants it is the one
    /// case worth reporting: logind has the key back
    pub(super) fn handle_exit(&mut self, status: Option<ExitStatus>) {
        if self.hold.take().is_none() {
            return;
        }
        warn!(
            ?status,
            "the power key inhibitor ended; the system handles the power key again"
        );
    }

    fn apply(&mut self, processes: &mut ProcessLauncher) {
        if !self.policy.inhibits_system() {
            self.release("the configuration returned the power key to the system");
            return;
        }
        self.take(processes);
        if !self.bound {
            warn!(
                "general.power_key is compositor but no binding names XF86PowerOff or code:124, \
                 so the power key does nothing"
            );
        }
    }

    fn take(&mut self, processes: &mut ProcessLauncher) {
        if self.hold.is_some() {
            return;
        }
        let Some(program) = self.systemd_inhibit.clone() else {
            if self.real_session {
                warn!(
                    "general.power_key is compositor but systemd-inhibit is not installed, \
                     so the system keeps the power key"
                );
            } else {
                info!("general.power_key is compositor but this is not a login session");
            }
            return;
        };
        // the helper reads a pipe this process holds, so its inhibitor lives
        // exactly as long as Sweets does
        let arguments = [
            OsString::from("--what=handle-power-key"),
            OsString::from("--mode=block"),
            OsString::from("--who=Sweets"),
            OsString::from("--why=the power key is bound in the compositor"),
            OsString::from("--"),
            OsString::from("cat"),
        ];
        match processes.launch_holding_stdin(&program, &arguments, ProcessTag::PowerInhibit) {
            Some(hold) => {
                self.hold = Some(hold);
                info!("asked logind to leave the power key to Sweets");
            }
            None => warn!("could not start the power key inhibitor; the system keeps the key"),
        }
    }

    fn release(&mut self, reason: &str) {
        if self.hold.take().is_some() {
            info!(reason, "released the power key inhibitor");
        }
    }
}
