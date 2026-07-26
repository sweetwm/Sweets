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

    pub(crate) fn launch(&mut self, direct: &sweets_config::DirectCommand, queued_for: Duration) {
        let program = direct.program();
        let mut command = Command::new(program);
        command
            .args(direct.arguments())
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env_remove("WAYLAND_SOCKET")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        reset_child_signal_mask(&mut command);

        match command.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.children.push(LaunchedProcess {
                    program: program.to_owned(),
                    pid,
                    child,
                });
                info!(
                    command = program,
                    pid,
                    queue_us = queued_for.as_micros(),
                    wayland_display = ?self.wayland_display,
                    "launched configured command"
                );
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                warn!(
                    command = program,
                    "configured executable was not found in PATH"
                );
            }
            Err(error) => {
                warn!(command = program, %error, "failed to launch configured command");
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
                        command = process.program,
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
                        command = process.program,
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
    program: String,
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

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        path::Path,
        thread,
        time::{Duration, Instant},
    };

    use sweets_config::BindingAction;

    use super::ProcessLauncher;

    #[test]
    fn repeated_short_lived_children_are_reaped() {
        let config = sweets_config::load_source(
            Path::new("process-test.lua"),
            br#"sweets.bind("SUPER+F12", "spawn", { "/bin/true" })"#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let command = config
            .bindings()
            .iter()
            .find_map(|binding| match binding.action() {
                BindingAction::Spawn(command) if command.program() == "/bin/true" => Some(command),
                _ => None,
            })
            .unwrap_or_else(|| panic!("test command must exist"));

        let mut launcher = ProcessLauncher::new(OsString::from("wayland-test"));
        for _ in 0..16 {
            launcher.launch(command, Duration::ZERO);
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        while !launcher.children.is_empty() && Instant::now() < deadline {
            launcher.reap_finished();
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            launcher.children.is_empty(),
            "all exact child handles should be reaped"
        );
    }
}
