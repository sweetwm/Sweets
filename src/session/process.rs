use std::{
    ffi::OsString,
    io,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::Duration,
};

use nix::sys::signal::{SigSet, SigmaskHow, sigprocmask};
use tracing::{info, warn};

pub(crate) struct ProcessLauncher {
    wayland_display: OsString,
    children: Vec<LaunchedProcess>,
}

impl ProcessLauncher {
    pub(crate) fn new(wayland_display: OsString) -> Self {
        Self {
            wayland_display,
            children: Vec::new(),
        }
    }

    pub(crate) fn launch_terminal(&mut self, queued_for: Duration) {
        let mut command = Command::new("foot");
        command
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env_remove("WAYLAND_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        reset_child_signal_mask(&mut command);

        match command.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.children.push(LaunchedProcess {
                    name: "foot",
                    pid,
                    child,
                });
                info!(
                    command = "foot",
                    pid,
                    queue_us = queued_for.as_micros(),
                    wayland_display = ?self.wayland_display,
                    "launched bootstrap terminal"
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                warn!("could not launch bootstrap terminal: foot was not found in PATH");
            }
            Err(error) => {
                warn!(%error, "failed to launch bootstrap terminal");
            }
        }
    }

    pub(crate) fn reap_finished(&mut self) {
        let mut index = 0;
        while index < self.children.len() {
            match self.children[index].child.try_wait() {
                Ok(Some(status)) => {
                    let process = self.children.swap_remove(index);
                    info!(
                        command = process.name,
                        pid = process.pid,
                        %status,
                        "reaped launched process"
                    );
                }
                Ok(None) => {
                    index += 1;
                }
                Err(error) => {
                    let process = self.children.swap_remove(index);
                    warn!(
                        command = process.name,
                        pid = process.pid,
                        %error,
                        "failed to reap launched process"
                    );
                }
            }
        }
    }
}

struct LaunchedProcess {
    name: &'static str,
    pid: u32,
    child: Child,
}

/// Clears calloop's inherited signal mask in the child immediately before exec.
#[allow(unsafe_code)]
fn reset_child_signal_mask(command: &mut Command) {
    // SAFETY: `pre_exec` runs after fork in the single-threaded child. The
    // closure only creates an empty value and performs the async-signal-safe
    // rt_sigprocmask system call. An empty set contains no libc-reserved signal.
    unsafe {
        command.pre_exec(|| {
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), None)
                .map_err(|error| io::Error::from_raw_os_error(error as i32))
        });
    }
}
