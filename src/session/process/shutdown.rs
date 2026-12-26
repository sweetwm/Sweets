use std::{
    ffi::OsString,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use tracing::{info, warn};

use super::{ProcessLauncher, ProcessTag};

impl ProcessLauncher {
    pub(crate) fn terminate_portable_startups(&self) {
        self.signal_portable_groups(Signal::SIGTERM);
    }

    pub(crate) fn portable_startups_running(&mut self) -> bool {
        let _ = self.reap_finished();
        self.has_portable_startups()
    }

    pub(crate) fn shutdown_owned(&mut self, kill_grace: Duration) {
        if self.has_portable_startups() {
            self.signal_portable_groups(Signal::SIGKILL);
            self.wait_for_owned(kill_grace);
        }
        if self.has_portable_startups() {
            warn!("some process-group-owned startup commands could not be reaped");
        }
        self.wait_for_scoped_startups(kill_grace);
        self.kill_remaining_session_children();
        self.wait_for_session_children(kill_grace);
        if self.has_session_children() {
            warn!("some session-owned direct children could not be reaped");
        }
    }

    /// systemd has been asked to stop the scopes and kills what outlasts their
    /// `TimeoutStopSec`. With `--scope` the direct child is the app itself, so killing it
    /// here would cut that time short
    pub(crate) fn leave_scoped_startups_to_systemd(&mut self) {
        let _ = self.reap_finished();
        let before = self.children.len();
        self.children
            .retain(|process| process.tag != ProcessTag::StartupScoped);
        let count = before - self.children.len();
        if count > 0 {
            info!(count, "left stopping startup commands to systemd");
        }
    }

    /// whether the helper took the request: it succeeded, or was still waiting for it
    pub(crate) fn run_helper_bounded(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout: Duration,
    ) -> bool {
        let mut command = Command::new(program);
        command.args(arguments);
        self.configure(&mut command, None);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                warn!(command = %program.display(), %error, "failed to launch shutdown helper");
                return false;
            }
        };
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        warn!(command = %program.display(), %status, "shutdown helper failed");
                    }
                    return status.success();
                }
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(error) => {
                    warn!(command = %program.display(), %error, "failed to wait for shutdown helper");
                    return false;
                }
            }
        }
        warn!(command = %program.display(), "shutdown helper exceeded its time limit");
        let _ = child.kill();
        let _ = child.wait();
        true
    }

    fn signal_portable_groups(&self, signal: Signal) {
        for process in self
            .children
            .iter()
            .filter(|process| process.tag == ProcessTag::StartupPortable)
        {
            if let Err(error) = killpg(Pid::from_raw(process.pid as i32), signal)
                && error != nix::errno::Errno::ESRCH
            {
                warn!(pid = process.pid, ?signal, %error, "failed to signal startup process group");
            }
        }
    }

    fn wait_for_owned(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while self.has_portable_startups() && Instant::now() < deadline {
            let _ = self.reap_finished();
            if self.has_portable_startups() {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn has_portable_startups(&self) -> bool {
        self.children
            .iter()
            .any(|process| process.tag == ProcessTag::StartupPortable)
    }

    fn wait_for_scoped_startups(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while self.has_scoped_startups() && Instant::now() < deadline {
            let _ = self.reap_finished();
            if self.has_scoped_startups() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        for process in self
            .children
            .iter_mut()
            .filter(|process| process.tag == ProcessTag::StartupScoped)
        {
            let _ = process.child.kill();
        }
        let _ = self.reap_finished();
    }

    fn has_scoped_startups(&self) -> bool {
        self.children
            .iter()
            .any(|process| process.tag == ProcessTag::StartupScoped)
    }

    fn kill_remaining_session_children(&mut self) {
        for process in self
            .children
            .iter_mut()
            .filter(|process| process.tag != ProcessTag::Ordinary)
        {
            let _ = process.child.kill();
        }
    }

    fn wait_for_session_children(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while self.has_session_children() && Instant::now() < deadline {
            let _ = self.reap_finished();
            if self.has_session_children() {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn has_session_children(&self) -> bool {
        self.children
            .iter()
            .any(|process| process.tag != ProcessTag::Ordinary)
    }
}
