use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    time::Duration,
};

use nix::{
    sys::signal::{SigHandler, SigSet, SigmaskHow, Signal, signal, sigprocmask},
    unistd::setsid,
};
use tracing::{info, warn};

mod shutdown;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessTag {
    Ordinary,
    LockRestart,
    SessionReset,
    EnvironmentCleanup,
    ActivationSync,
    ActivationRefresh,
    TargetStart,
    PortalRefresh,
    PowerInhibit,
    StartupPortable,
    StartupScoped,
}

pub(crate) struct ProcessExit {
    pub(crate) tag: ProcessTag,
    pub(crate) status: Option<ExitStatus>,
}

pub(crate) struct ProcessLauncher {
    wayland_display: OsString,
    x11_display: Option<OsString>,
    ipc_socket: Option<OsString>,
    environment: Vec<(OsString, OsString)>,
    managed_environment: Vec<OsString>,
    cursor_theme: Option<OsString>,
    cursor_size: OsString,
    children: Vec<LaunchedProcess>,
}

impl ProcessLauncher {
    #[cfg(test)]
    pub(crate) fn new(
        wayland_display: OsString,
        environment: &[sweets_config::EnvironmentVariable],
        cursor: &sweets_config::CursorConfig,
    ) -> Self {
        Self::new_with_ipc(wayland_display, None, environment, cursor, None)
    }

    pub(crate) fn new_with_ipc(
        wayland_display: OsString,
        ipc_socket: Option<&Path>,
        environment: &[sweets_config::EnvironmentVariable],
        cursor: &sweets_config::CursorConfig,
        x11_display: Option<OsString>,
    ) -> Self {
        let environment = owned_environment(environment);
        Self {
            wayland_display,
            x11_display,
            ipc_socket: ipc_socket.map(Path::as_os_str).map(OsString::from),
            managed_environment: environment.iter().map(|(name, _)| name.clone()).collect(),
            environment,
            cursor_theme: cursor.theme().map(Into::into),
            cursor_size: cursor.size().to_string().into(),
            children: Vec::new(),
        }
    }

    pub(crate) fn replace_cursor(&mut self, cursor: &sweets_config::CursorConfig) {
        self.cursor_theme = cursor.theme().map(Into::into);
        self.cursor_size = cursor.size().to_string().into();
    }

    pub(crate) fn replace_x11_display(&mut self, display: Option<OsString>) {
        self.x11_display = display;
    }

    pub(crate) fn replace_environment(
        &mut self,
        environment: &[sweets_config::EnvironmentVariable],
    ) {
        let environment = owned_environment(environment);
        for (name, _) in &environment {
            if !self.managed_environment.contains(name) {
                self.managed_environment.push(name.clone());
            }
        }
        self.environment = environment;
    }

    pub(crate) fn retain_managed_environment(&mut self, names: &[String]) {
        for name in names {
            let name = OsString::from(name);
            if !self.managed_environment.contains(&name) {
                self.managed_environment.push(name);
            }
        }
    }

    /// launches a configured command, exporting its activation token if any
    pub(crate) fn launch(
        &mut self,
        direct: &sweets_config::DirectCommand,
        activation_token: Option<&str>,
        queued_for: Duration,
    ) {
        let mut command = Command::new(direct.program());
        command.args(direct.arguments());
        self.configure(&mut command, false);
        if let Some(token) = activation_token {
            command
                .env("XDG_ACTIVATION_TOKEN", token)
                .env("DESKTOP_STARTUP_ID", token);
        }
        if let Some(process) =
            Self::start(command, OsStr::new(direct.program()), ProcessTag::Ordinary)
        {
            info!(
                command = process.program.as_str(),
                pid = process.pid,
                activation_token = activation_token.is_some(),
                queue_us = queued_for.as_micros(),
                wayland_display = ?self.wayland_display,
                "launched configured command"
            );
            self.children.push(process);
        }
    }

    pub(crate) fn launch_lock_restart(&mut self, direct: &sweets_config::DirectCommand) -> bool {
        let Some(process) = self.spawn_direct(direct, ProcessTag::LockRestart, false) else {
            return false;
        };
        info!(
            command = process.program.as_str(),
            pid = process.pid,
            "launched replacement screen locker"
        );
        self.children.push(process);
        true
    }

    pub(crate) fn launch_helper(
        &mut self,
        program: &Path,
        arguments: &[OsString],
        tag: ProcessTag,
    ) -> bool {
        let mut command = Command::new(program);
        command.args(arguments);
        match self.spawn(command, program.as_os_str(), tag, false) {
            Some(process) => {
                info!(
                    command = process.program.as_str(),
                    pid = process.pid,
                    ?tag,
                    "launched session helper"
                );
                self.children.push(process);
                true
            }
            None => false,
        }
    }

    /// launches a helper whose stdin is a pipe the caller keeps
    pub(crate) fn launch_holding_stdin(
        &mut self,
        program: &Path,
        arguments: &[OsString],
        tag: ProcessTag,
    ) -> Option<ChildStdin> {
        let mut command = Command::new(program);
        command.args(arguments);
        self.configure(&mut command, false);
        command.stdin(Stdio::piped());
        let mut process = Self::start(command, program.as_os_str(), tag)?;
        let Some(pipe) = process.child.stdin.take() else {
            // without the pipe there is no way to end it again
            warn!(
                pid = process.pid,
                ?tag,
                "session helper gave up no stdin pipe"
            );
            let _ = process.child.kill();
            self.children.push(process);
            return None;
        };
        info!(
            command = process.program.as_str(),
            pid = process.pid,
            ?tag,
            "launched pipe-held session helper"
        );
        self.children.push(process);
        Some(pipe)
    }

    pub(crate) fn launch_portable_startup(&mut self, direct: &sweets_config::DirectCommand) {
        if let Some(process) = self.spawn_direct(direct, ProcessTag::StartupPortable, true) {
            info!(
                command = process.program.as_str(),
                pid = process.pid,
                "launched process-group-owned startup command"
            );
            self.children.push(process);
        }
    }

    pub(crate) fn launch_scoped_startup(
        &mut self,
        systemd_run: &Path,
        slice: &str,
        direct: &sweets_config::DirectCommand,
    ) {
        let mut arguments = vec![
            OsString::from("--user"),
            OsString::from("--scope"),
            OsString::from("--quiet"),
            OsString::from("--collect"),
            OsString::from(format!("--slice={slice}")),
            OsString::from("--property=TimeoutStopSec=5s"),
            OsString::from("--"),
        ];
        arguments.extend(direct.argv().iter().map(OsString::from));
        let _ = self.launch_helper(systemd_run, &arguments, ProcessTag::StartupScoped);
    }

    pub(crate) fn reap_finished(&mut self) -> Vec<ProcessExit> {
        let mut exits = Vec::new();
        let mut index = 0;
        while index < self.children.len() {
            match self.children[index].child.try_wait() {
                Ok(Some(status)) => {
                    let process = self.children.swap_remove(index);
                    info!(
                        command = process.program.as_str(),
                        pid = process.pid,
                        ?process.tag,
                        %status,
                        "reaped launched process"
                    );
                    exits.push(ProcessExit {
                        tag: process.tag,
                        status: Some(status),
                    });
                }
                Ok(None) => index += 1,
                Err(error) => {
                    let process = self.children.swap_remove(index);
                    warn!(
                        command = process.program.as_str(),
                        pid = process.pid,
                        ?process.tag,
                        %error,
                        "failed to reap launched process"
                    );
                    exits.push(ProcessExit {
                        tag: process.tag,
                        status: None,
                    });
                }
            }
        }
        exits
    }

    pub(crate) fn terminate_tag(&mut self, tag: ProcessTag) {
        for process in self
            .children
            .iter_mut()
            .filter(|process| process.tag == tag)
        {
            if let Err(error) = process.child.kill() {
                warn!(pid = process.pid, ?tag, %error, "failed to terminate timed-out helper");
            }
        }
    }

    pub(crate) fn activation_environment(&self) -> Vec<OsString> {
        let mut environment = self
            .environment
            .iter()
            .filter(|(name, _)| {
                let name = name.as_os_str();
                name != OsStr::new("XCURSOR_SIZE")
                    && name != OsStr::new("SWEETS_SOCKET")
                    && name != OsStr::new("DISPLAY")
                    && (self.cursor_theme.is_none() || name != OsStr::new("XCURSOR_THEME"))
            })
            .map(|(name, value)| assignment(name, value))
            .collect::<Vec<_>>();
        environment.extend([
            assignment(OsStr::new("WAYLAND_DISPLAY"), &self.wayland_display),
            assignment(OsStr::new("XCURSOR_SIZE"), &self.cursor_size),
            OsString::from("XDG_CURRENT_DESKTOP=Sweets"),
            OsString::from("XDG_SESSION_DESKTOP=sweets"),
            OsString::from("DESKTOP_SESSION=sweets"),
            OsString::from("XDG_SESSION_TYPE=wayland"),
        ]);
        environment.push(assignment(
            OsStr::new("DISPLAY"),
            self.x11_display.as_deref().unwrap_or_default(),
        ));
        if let Some(socket) = &self.ipc_socket {
            environment.push(assignment(OsStr::new("SWEETS_SOCKET"), socket));
        }
        if let Some(theme) = self.cursor_theme.as_ref() {
            environment.push(assignment(OsStr::new("XCURSOR_THEME"), theme));
        }
        environment
    }

    fn spawn_direct(
        &self,
        direct: &sweets_config::DirectCommand,
        tag: ProcessTag,
        new_session: bool,
    ) -> Option<LaunchedProcess> {
        let mut command = Command::new(direct.program());
        command.args(direct.arguments());
        self.spawn(command, OsStr::new(direct.program()), tag, new_session)
    }

    fn spawn(
        &self,
        mut command: Command,
        program: &OsStr,
        tag: ProcessTag,
        new_session: bool,
    ) -> Option<LaunchedProcess> {
        self.configure(&mut command, new_session);
        Self::start(command, program, tag)
    }

    fn start(mut command: Command, program: &OsStr, tag: ProcessTag) -> Option<LaunchedProcess> {
        match command.spawn() {
            Ok(child) => Some(LaunchedProcess {
                program: program.to_string_lossy().into_owned(),
                pid: child.id(),
                tag,
                child,
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                warn!(
                    command = %program.to_string_lossy(),
                    "configured executable was not found in PATH"
                );
                None
            }
            Err(error) => {
                warn!(command = %program.to_string_lossy(), %error, "failed to launch command");
                None
            }
        }
    }

    fn configure(&self, command: &mut Command, new_session: bool) {
        for name in &self.managed_environment {
            command.env_remove(name);
        }
        command
            .envs(self.environment.iter().cloned())
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env("XCURSOR_SIZE", &self.cursor_size)
            .env("XDG_CURRENT_DESKTOP", "Sweets")
            .env("XDG_SESSION_DESKTOP", "sweets")
            .env("DESKTOP_SESSION", "sweets")
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove("WAYLAND_SOCKET")
            // only a token Sweets minted for this launch means anything here
            .env_remove("XDG_ACTIVATION_TOKEN")
            .env_remove("DESKTOP_STARTUP_ID")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command.env_remove("DISPLAY");
        if let Some(display) = self.x11_display.as_ref() {
            command.env("DISPLAY", display);
        }
        if let Some(theme) = self.cursor_theme.as_ref() {
            command.env("XCURSOR_THEME", theme);
        }
        if let Some(socket) = self.ipc_socket.as_ref() {
            command.env("SWEETS_SOCKET", socket);
        } else {
            command.env_remove("SWEETS_SOCKET");
        }
        configure_child(command, new_session);
    }
}

fn owned_environment(
    environment: &[sweets_config::EnvironmentVariable],
) -> Vec<(OsString, OsString)> {
    environment
        .iter()
        .map(|entry| (entry.name().into(), entry.value().into()))
        .collect()
}

fn assignment(name: &OsStr, value: &OsStr) -> OsString {
    let mut assignment = OsString::from(name);
    assignment.push("=");
    assignment.push(value);
    assignment
}

struct LaunchedProcess {
    program: String,
    pid: u32,
    tag: ProcessTag,
    child: Child,
}

/// restores ordinary child signal state and optionally creates an owned session.
#[expect(
    unsafe_code,
    reason = "Command::pre_exec runs a closure after fork; the invariant is stated below"
)]
fn configure_child(command: &mut Command, new_session: bool) {
    // sAFETY: `pre_exec` runs after fork in the single-threaded child. The
    // closure performs only async-signal-safe signal-mask and setsid syscalls.
    unsafe {
        command.pre_exec(move || {
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), None)
                .map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            signal(Signal::SIGPIPE, SigHandler::SigDfl)
                .map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            if new_session {
                setsid().map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, path::Path, process::Command, thread, time::Duration};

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

        let mut launcher = ProcessLauncher::new(
            OsString::from("wayland-test"),
            config.environment(),
            config.cursor(),
        );
        for _ in 0..16 {
            launcher.launch(command, None, Duration::ZERO);
        }

        for _ in 0..2_000 {
            let _ = launcher.reap_finished();
            if launcher.children.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            launcher.children.is_empty(),
            "all exact child handles should be reaped"
        );
    }

    #[test]
    fn removed_config_environment_stays_removed_from_future_children() {
        let configured = sweets_config::load_source(
            Path::new("environment-test.lua"),
            br#"
                sweets.env("SWEETS_TEST_MANAGED", "configured")
                sweets.cursor({ theme = "Adwaita", size = 32 })
            "#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let defaults = sweets_config::Config::default();
        let mut launcher = ProcessLauncher::new(
            OsString::from("wayland-test"),
            configured.environment(),
            configured.cursor(),
        );
        launcher.retain_managed_environment(&[String::from("SWEETS_TEST_PRIOR")]);
        launcher.replace_environment(defaults.environment());

        let mut command = Command::new("/bin/true");
        launcher.configure(&mut command, false);
        let managed = command
            .get_envs()
            .find(|(name, _)| *name == "SWEETS_TEST_MANAGED");
        assert!(
            managed.is_some_and(|(_, value)| value.is_none()),
            "a name previously owned by config must not fall back to the inherited value"
        );
        assert!(
            command
                .get_envs()
                .any(|(name, value)| { name == "SWEETS_TEST_PRIOR" && value.is_none() })
        );
        assert!(command.get_envs().any(|(name, value)| {
            name == "XCURSOR_THEME" && value == Some(std::ffi::OsStr::new("Adwaita"))
        }));
        assert!(command.get_envs().any(|(name, value)| {
            name == "XCURSOR_SIZE" && value == Some(std::ffi::OsStr::new("32"))
        }));

        launcher.replace_cursor(defaults.cursor());
        let mut restored = Command::new("/bin/true");
        launcher.configure(&mut restored, false);
        assert!(restored.get_envs().all(|(name, _)| name != "XCURSOR_THEME"));
        assert!(restored.get_envs().any(|(name, value)| {
            name == "XCURSOR_SIZE" && value == Some(std::ffi::OsStr::new("24"))
        }));
    }

    #[test]
    fn activation_environment_has_unique_authoritative_session_values() {
        let configured = sweets_config::load_source(
            Path::new("activation-environment-test.lua"),
            br#"
                sweets.env("XCURSOR_SIZE", "96")
                sweets.env("XCURSOR_THEME", "Configured")
                sweets.env("SWEETS_SOCKET", "/wrong/socket")
                sweets.cursor({ theme = "Adwaita", size = 32 })
            "#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let launcher = ProcessLauncher::new_with_ipc(
            OsString::from("wayland-test"),
            Some(Path::new("/runtime/sweets-wayland-test.sock")),
            configured.environment(),
            configured.cursor(),
            Some(OsString::from(":27")),
        );
        let environment = launcher.activation_environment();

        assert_eq!(
            environment
                .iter()
                .filter(|value| value.to_string_lossy().starts_with("XCURSOR_SIZE="))
                .count(),
            1
        );
        assert_eq!(
            environment
                .iter()
                .filter(|value| value.to_string_lossy().starts_with("SWEETS_SOCKET="))
                .count(),
            1
        );
        assert_eq!(
            environment
                .iter()
                .filter(|value| value.to_string_lossy().starts_with("XCURSOR_THEME="))
                .count(),
            1
        );
        assert!(environment.contains(&OsString::from("XCURSOR_SIZE=32")));
        assert!(environment.contains(&OsString::from("XCURSOR_THEME=Adwaita")));
        assert!(environment.contains(&OsString::from("WAYLAND_DISPLAY=wayland-test")));
        assert_eq!(
            environment
                .iter()
                .filter(|value| value.to_string_lossy().starts_with("DISPLAY="))
                .count(),
            1
        );
        assert!(environment.contains(&OsString::from("DISPLAY=:27")));
        assert!(environment.contains(&OsString::from(
            "SWEETS_SOCKET=/runtime/sweets-wayland-test.sock"
        )));

        let compatible = sweets_config::load_source(
            Path::new("activation-environment-compatibility-test.lua"),
            br#"
                sweets.env("XCURSOR_SIZE", "96")
                sweets.env("XCURSOR_THEME", "Configured")
            "#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let launcher = ProcessLauncher::new(
            OsString::from("wayland-test"),
            compatible.environment(),
            compatible.cursor(),
        );
        let environment = launcher.activation_environment();
        assert!(environment.contains(&OsString::from("XCURSOR_SIZE=24")));
        assert!(environment.contains(&OsString::from("XCURSOR_THEME=Configured")));
        assert!(environment.contains(&OsString::from("DISPLAY=")));
    }

    #[test]
    fn child_display_never_falls_back_to_an_inherited_or_configured_server() {
        let configured = sweets_config::Config::default();

        let absent = ProcessLauncher::new(
            OsString::from("wayland-test"),
            configured.environment(),
            configured.cursor(),
        );
        let mut command = Command::new("/bin/true");
        absent.configure(&mut command, false);
        assert!(
            command
                .get_envs()
                .any(|(name, value)| { name == "DISPLAY" && value.is_none() })
        );

        let present = ProcessLauncher::new_with_ipc(
            OsString::from("wayland-test"),
            None,
            configured.environment(),
            configured.cursor(),
            Some(OsString::from(":42")),
        );
        let mut command = Command::new("/bin/true");
        present.configure(&mut command, false);
        assert!(command.get_envs().any(|(name, value)| {
            name == "DISPLAY" && value == Some(std::ffi::OsStr::new(":42"))
        }));
    }

    #[test]
    fn portable_startup_shutdown_escalates_and_reaps_the_direct_child() {
        let config = sweets_config::load_source(
            Path::new("shutdown-test.lua"),
            br#"sweets.exec_once({ "/bin/sh", "-c", "trap '' TERM; sleep 30" })"#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let mut launcher = ProcessLauncher::new(
            OsString::from("wayland-test"),
            config.environment(),
            config.cursor(),
        );
        let command = config
            .startup_commands()
            .first()
            .unwrap_or_else(|| panic!("test startup command must exist"));
        launcher.launch_portable_startup(command);

        launcher.shutdown_owned(Duration::from_millis(10), Duration::from_millis(100));
        assert!(
            launcher.children.is_empty(),
            "bounded shutdown must reap the retained startup child"
        );
    }
}
