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
use rustix::fs::Mode;
use sweets_session::SESSION_UMASK_ENV;
use tracing::{info, warn};

mod environment;
mod shutdown;
mod terminal;

use environment::{login_umask, owned_environment};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessTag {
    Ordinary,
    LockRestart,
    SessionReset,
    EnvironmentCleanup,
    ActivationCleanup,
    TimedOutHelper,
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
    environment: Vec<(OsString, Option<OsString>)>,
    managed_environment: Vec<OsString>,
    cursor_theme: Option<OsString>,
    cursor_size: OsString,
    login_umask: Option<Mode>,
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
            login_umask: login_umask(),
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
    ) -> bool {
        let mut command = Command::new(direct.program());
        command.args(direct.arguments());
        self.configure(&mut command, Some(ProcessTag::Ordinary));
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
            true
        } else {
            false
        }
    }

    pub(crate) fn launch_lock_restart(&mut self, direct: &sweets_config::DirectCommand) -> bool {
        let Some(process) = self.spawn_direct(direct, ProcessTag::LockRestart) else {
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
        match self.spawn(command, program.as_os_str(), tag) {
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
        self.configure(&mut command, Some(tag));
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
        if let Some(process) = self.spawn_direct(direct, ProcessTag::StartupPortable) {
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
            // A late exit must not complete a replacement with the same tag.
            process.tag = ProcessTag::TimedOutHelper;
        }
    }

    fn spawn_direct(
        &self,
        direct: &sweets_config::DirectCommand,
        tag: ProcessTag,
    ) -> Option<LaunchedProcess> {
        let mut command = Command::new(direct.program());
        command.args(direct.arguments());
        self.spawn(command, OsStr::new(direct.program()), tag)
    }

    fn spawn(
        &self,
        mut command: Command,
        program: &OsStr,
        tag: ProcessTag,
    ) -> Option<LaunchedProcess> {
        self.configure(&mut command, Some(tag));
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

    fn configure(&self, command: &mut Command, tag: Option<ProcessTag>) {
        for name in &self.managed_environment {
            command.env_remove(name);
        }
        command
            .envs(
                self.environment
                    .iter()
                    .filter_map(|(name, value)| value.as_ref().map(|value| (name, value))),
            )
            .env("WAYLAND_DISPLAY", &self.wayland_display)
            .env("XCURSOR_SIZE", &self.cursor_size)
            .env("XDG_CURRENT_DESKTOP", "Sweets")
            .env("XDG_SESSION_DESKTOP", "sweets")
            .env("DESKTOP_SESSION", "sweets")
            .env("XDG_SESSION_TYPE", "wayland")
            .env_remove(SESSION_UMASK_ENV)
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
        let login_umask = match tag {
            Some(
                ProcessTag::Ordinary
                | ProcessTag::StartupPortable
                | ProcessTag::StartupScoped
                | ProcessTag::LockRestart,
            ) => self.login_umask,
            _ => None,
        };
        configure_child(
            command,
            tag == Some(ProcessTag::StartupPortable),
            login_umask,
        );
    }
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
fn configure_child(command: &mut Command, new_session: bool, login_umask: Option<Mode>) {
    // SAFETY: The post-fork closure only calls async-signal-safe syscalls.
    unsafe {
        command.pre_exec(move || {
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), None)
                .map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            signal(Signal::SIGPIPE, SigHandler::SigDfl)
                .map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            if let Some(mask) = login_umask {
                rustix::process::umask(mask);
            }
            if new_session {
                setsid().map_err(|error| io::Error::from_raw_os_error(error as i32))?;
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::{OsStr, OsString},
        path::Path,
        process::Command,
        thread,
        time::Duration,
    };

    use sweets_config::BindingAction;

    use super::{Mode, ProcessLauncher, ProcessTag, SESSION_UMASK_ENV};

    #[test]
    fn app_children_restore_the_login_umask() {
        let config = sweets_config::Config::default();
        let mut launcher = ProcessLauncher::new(
            OsString::from("wayland-test"),
            config.environment(),
            config.cursor(),
        );
        for bits in [0o022, 0o002, 0o077] {
            launcher.login_umask = Some(Mode::from(bits));
            let mut command = Command::new("sh");
            command.args([
                "-ec",
                r#"test -z "${SWEETS_SESSION_UMASK+x}"
                   case "$(umask)" in "$1"|"0$1") exit 0;; esac
                   exit 1"#,
                "sh",
                &format!("{bits:03o}"),
            ]);
            command.env(SESSION_UMASK_ENV, "stale");
            launcher.configure(&mut command, Some(ProcessTag::Ordinary));
            let status = command.status().expect("run child umask probe");
            assert!(status.success(), "app should receive umask {bits:04o}");
        }
    }

    #[test]
    fn repeated_short_lived_children_are_reaped() {
        let config = sweets_config::load_source(
            Path::new("process-test.lua"),
            br#"sweets.bind("SUPER+F12", "spawn", { "true" })"#,
        )
        .unwrap_or_else(|error| panic!("test config must load: {error}"));
        let command = config
            .bindings()
            .iter()
            .find_map(|binding| match binding.action() {
                BindingAction::Spawn(command) if command.program() == "true" => Some(command),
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
                sweets.unset_env("SWEETS_TEST_UNSET")
                sweets.env("SWEETS_TEST_EMPTY", "")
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
        let mut initial = Command::new("true");
        launcher.configure(&mut initial, None);
        assert!(
            initial
                .get_envs()
                .any(|(name, value)| name == "SWEETS_TEST_UNSET" && value.is_none())
        );
        assert!(
            initial
                .get_envs()
                .any(|(name, value)| name == "SWEETS_TEST_EMPTY"
                    && value == Some(std::ffi::OsStr::new("")))
        );
        launcher.retain_managed_environment(&[String::from("SWEETS_TEST_PRIOR")]);
        launcher.replace_environment(defaults.environment());

        let mut command = Command::new("true");
        launcher.configure(&mut command, None);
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
        let mut restored = Command::new("true");
        launcher.configure(&mut restored, None);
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
                sweets.unset_env("XCURSOR_SIZE")
                sweets.unset_env("XCURSOR_THEME")
                sweets.unset_env("SWEETS_SOCKET")
                sweets.unset_env("SWEETS_TEST_UNSET")
                sweets.env("SWEETS_TEST_EMPTY", "")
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
                .filter(|name| *name == "XCURSOR_SIZE")
                .count(),
            1
        );
        assert_eq!(
            environment
                .iter()
                .filter(|name| *name == "SWEETS_SOCKET")
                .count(),
            1
        );
        assert_eq!(
            environment
                .iter()
                .filter(|name| *name == "XCURSOR_THEME")
                .count(),
            1
        );
        assert_eq!(
            launcher.activation_unset_names(),
            [OsString::from("SWEETS_TEST_UNSET")]
        );
        assert!(environment.contains(&OsString::from("SWEETS_TEST_EMPTY=")));
        assert!(
            !environment
                .iter()
                .any(|entry| entry.to_string_lossy().starts_with("SWEETS_TEST_UNSET"))
        );
        assert_eq!(
            environment.iter().filter(|name| *name == "DISPLAY").count(),
            1
        );
        // the helper reads the values from its environment
        let mut command = Command::new("true");
        launcher.configure(&mut command, Some(ProcessTag::ActivationSync));
        for (name, value) in [
            ("XCURSOR_SIZE", "32"),
            ("XCURSOR_THEME", "Adwaita"),
            ("WAYLAND_DISPLAY", "wayland-test"),
            ("DISPLAY", ":27"),
            ("SWEETS_SOCKET", "/runtime/sweets-wayland-test.sock"),
        ] {
            assert!(environment.contains(&OsString::from(name)), "{name}");
            let (name, value) = (OsStr::new(name), OsStr::new(value));
            assert!(command.get_envs().any(|entry| entry == (name, Some(value))));
        }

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
        assert!(environment.contains(&OsString::from("XCURSOR_SIZE")));
        assert!(environment.contains(&OsString::from("XCURSOR_THEME")));
        let values = launcher.activation_values();
        assert!(values.contains(&(OsStr::new("XCURSOR_SIZE"), OsStr::new("24"))));
        assert!(values.contains(&(OsStr::new("XCURSOR_THEME"), OsStr::new("Configured"))));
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
        let mut command = Command::new("true");
        absent.configure(&mut command, None);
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
        let mut command = Command::new("true");
        present.configure(&mut command, None);
        assert!(command.get_envs().any(|(name, value)| {
            name == "DISPLAY" && value == Some(std::ffi::OsStr::new(":42"))
        }));
    }

    #[test]
    fn portable_startup_shutdown_escalates_and_reaps_the_direct_child() {
        let config = sweets_config::load_source(
            Path::new("shutdown-test.lua"),
            br#"sweets.exec_once({ "sh", "-c", "trap '' TERM; sleep 30" })"#,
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

        launcher.terminate_portable_startups();
        launcher.shutdown_owned(Duration::from_millis(100));
        assert!(
            launcher.children.is_empty(),
            "bounded shutdown must reap the retained startup child"
        );
    }
}
