use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

use sweets_session::STALE_SESSION_NAMES;

static TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

#[test]
fn retains_ten_managed_logs_and_preserves_unrelated_files() {
    let fixture = Fixture::new("archive");
    for _ in 0..12 {
        let output = fixture.launcher("true").output();
        assert_success(&output);
    }

    let sessions = fixture.state.join("sweets/sessions");
    let unrelated = sessions.join("sweets-not-a-managed-session.log");
    fs::write(&unrelated, b"keep me").unwrap_or_else(|error| panic!("fixture write: {error}"));
    let output = fixture.launcher("true").output();
    assert_success(&output);

    let managed = managed_logs(&sessions);
    assert_eq!(managed.len(), 10);
    assert!(unrelated.is_file());
    assert!(managed.iter().all(|path| permission_mode(path) == 0o600));
    assert_eq!(permission_mode(&fixture.state.join("sweets")), 0o700);
    assert_eq!(permission_mode(&sessions), 0o700);

    let current = fixture.state.join("sweets/sweets.log");
    let target =
        fs::read_link(&current).unwrap_or_else(|error| panic!("current log link missing: {error}"));
    assert!(target.starts_with("sessions"));
    assert!(fixture.state.join("sweets").join(target).is_file());
}

#[test]
fn explicit_log_override_does_not_mutate_the_archive() {
    let fixture = Fixture::new("override");
    assert_success(&fixture.launcher("true").output());
    let current = fixture.state.join("sweets/sweets.log");
    let before_target =
        fs::read_link(&current).unwrap_or_else(|error| panic!("current log link missing: {error}"));
    let before_logs = managed_logs(&fixture.state.join("sweets/sessions"));

    let override_log = fixture.root.join("override.log");
    let mut command = fixture.launcher("true");
    command.env("SWEETS_SESSION_LOG", &override_log);
    assert_success(&command.output());

    assert!(override_log.is_file());
    assert_eq!(permission_mode(&override_log), 0o600);
    assert_eq!(
        fs::read_link(current).unwrap_or_else(|error| panic!("current log link missing: {error}")),
        before_target
    );
    assert_eq!(
        managed_logs(&fixture.state.join("sweets/sessions")),
        before_logs
    );
}

/// a debug-log session must actually be verbose.
#[test]
fn a_debug_log_session_is_verbose_and_defers_to_an_explicit_filter() {
    let fixture = Fixture::new("debug-filter");
    let default_log = fixture.root.join("default.log");
    let mut command = fixture.launcher("env");
    command
        .arg("--debug-log")
        .env("SWEETS_SESSION_LOG", &default_log);
    command.env_remove("RUST_LOG");
    assert_success(&command.output());
    let log = fs::read_to_string(&default_log)
        .unwrap_or_else(|error| panic!("cannot read debug log: {error}"));
    assert!(
        log.lines().any(|line| line
            == "RUST_LOG=sweets=info,sweets::shell=debug,sweets::rendering=debug,\
                    smithay::backend::renderer::gles::shaders=error"),
        "debug-log session did not raise the filter"
    );

    assert!(
        log.lines()
            .any(|line| line == "SWEETS_DEBUG_PRESENTATION_COVERAGE=1"),
        "debug-log session did not arm the coverage probe"
    );

    let explicit_log = fixture.root.join("explicit.log");
    let mut command = fixture.launcher("env");
    command
        .arg("--debug-log")
        .env("SWEETS_SESSION_LOG", &explicit_log)
        .env("RUST_LOG", "sweets=trace");
    assert_success(&command.output());
    let log = fs::read_to_string(&explicit_log)
        .unwrap_or_else(|error| panic!("cannot read debug log: {error}"));
    assert!(
        log.lines().any(|line| line == "RUST_LOG=sweets=trace"),
        "explicit filter was overridden"
    );

    let plain_log = fixture.root.join("plain.log");
    let mut command = fixture.launcher("env");
    command.env("SWEETS_SESSION_LOG", &plain_log);
    command.env_remove("RUST_LOG");
    assert_success(&command.output());
    let log = fs::read_to_string(&plain_log)
        .unwrap_or_else(|error| panic!("cannot read session log: {error}"));
    assert!(
        !log.lines().any(|line| line.starts_with("RUST_LOG=")),
        "an ordinary session gained a filter it did not ask for"
    );
    assert!(
        !log.lines()
            .any(|line| line.starts_with("SWEETS_DEBUG_PRESENTATION_COVERAGE=")),
        "an ordinary session gained the per-frame coverage probe"
    );
}

#[test]
fn prepares_the_native_session_environment_before_exec() {
    let fixture = Fixture::new("environment");
    let override_log = fixture.root.join("environment.log");
    let mut command = fixture.launcher("env");
    command
        .env("SWEETS_SESSION_LOG", &override_log)
        .env("QT_QPA_PLATFORMTHEME", "qt6ct")
        .env("GTK_THEME", "Adwaita:dark")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/runtime/bus")
        .env("SSH_AUTH_SOCK", "/runtime/keyring/ssh")
        .env("XCURSOR_THEME", "Adwaita");
    for name in STALE_SESSION_NAMES.iter().copied() {
        command.env(name, "stale-value");
    }
    assert_success(&command.output());

    let log = fs::read_to_string(override_log)
        .unwrap_or_else(|error| panic!("cannot read environment log: {error}"));
    for expected in [
        "XDG_CURRENT_DESKTOP=Sweets",
        "XDG_SESSION_DESKTOP=sweets",
        "DESKTOP_SESSION=sweets",
        "XDG_SESSION_TYPE=wayland",
        "SWEETS_BACKEND=native",
        "SWEETS_SESSION=1",
    ] {
        assert!(
            log.lines().any(|line| line == expected),
            "missing {expected}"
        );
    }
    for name in STALE_SESSION_NAMES {
        let removed = format!("{name}=stale-value");
        assert!(
            !log.lines().any(|line| line == removed),
            "retained {removed}"
        );
    }
    for preserved in [
        "QT_QPA_PLATFORMTHEME=qt6ct",
        "GTK_THEME=Adwaita:dark",
        "DBUS_SESSION_BUS_ADDRESS=unix:path=/runtime/bus",
        "SSH_AUTH_SOCK=/runtime/keyring/ssh",
        "XCURSOR_THEME=Adwaita",
    ] {
        assert!(
            log.lines().any(|line| line == preserved),
            "missing preserved environment: {preserved}"
        );
    }
}

#[test]
fn rejects_an_invalid_debug_environment_value_with_usage_status() {
    let fixture = Fixture::new("invalid-debug");
    let output = fixture
        .launcher("true")
        .env("SWEETS_SESSION_DEBUG_LOG", "sometimes")
        .output()
        .unwrap_or_else(|error| panic!("launcher did not run: {error}"));
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("SWEETS_SESSION_DEBUG_LOG must be 0 or 1")
    );
}

#[test]
fn rejects_an_insecure_runtime_directory() {
    let fixture = Fixture::new("runtime-mode");
    fs::set_permissions(&fixture.runtime, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("cannot change runtime permissions: {error}"));
    let output = fixture
        .launcher("true")
        .output()
        .unwrap_or_else(|error| panic!("launcher did not run: {error}"));
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("XDG_RUNTIME_DIR must have mode 0700")
    );
}

#[test]
fn refuses_to_follow_an_explicit_log_symlink() {
    let fixture = Fixture::new("log-symlink");
    let target = fixture.root.join("target.log");
    let override_log = fixture.root.join("override.log");
    fs::write(&target, b"unchanged")
        .unwrap_or_else(|error| panic!("cannot create symlink target: {error}"));
    symlink(&target, &override_log)
        .unwrap_or_else(|error| panic!("cannot create log symlink: {error}"));

    let output = fixture
        .launcher("true")
        .env("SWEETS_SESSION_LOG", &override_log)
        .output()
        .unwrap_or_else(|error| panic!("launcher did not run: {error}"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a regular file"));
    assert_eq!(
        fs::read(&target).unwrap_or_else(|error| panic!("cannot read symlink target: {error}")),
        b"unchanged"
    );
}

struct Fixture {
    root: PathBuf,
    runtime: PathBuf,
    state: PathBuf,
    empty_path: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "sweets-session-test-{name}-{}-{serial}",
            std::process::id()
        ));
        let runtime = root.join("runtime");
        let state = root.join("state");
        let empty_path = root.join("bin");
        create_private_dir(&runtime);
        create_private_dir(&state);
        create_private_dir(&empty_path);
        Self {
            root,
            runtime,
            state,
            empty_path,
        }
    }

    #[expect(clippy::panic, reason = "test fixture requires a coreutils executable")]
    fn launcher(&self, program: &str) -> Command {
        // Resolve before clearing PATH: optional systemd/D-Bus helpers must stay
        // unavailable, while coreutils may live in a Nix store prefix.
        let path = std::env::var_os("PATH").unwrap_or_default();
        let sweets_binary = std::env::split_paths(&path)
            .map(|directory| directory.join(program))
            .find(|candidate| {
                fs::metadata(candidate).is_ok_and(|metadata| {
                    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                })
            })
            .unwrap_or_else(|| panic!("test program {program} is missing from PATH"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_sweets-session"));
        command
            .env_clear()
            .env("HOME", &self.root)
            .env("PATH", &self.empty_path)
            .env("USER", "sweets-test")
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_STATE_HOME", &self.state)
            .env("SWEETS_BINARY", sweets_binary);
        command
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[expect(
    clippy::panic,
    reason = "test fixture helper; clippy's test detection does not reach a \
              free function in an integration-test crate"
)]
fn create_private_dir(path: &Path) {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .unwrap_or_else(|error| panic!("cannot create fixture directory: {error}"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .unwrap_or_else(|error| panic!("cannot secure fixture directory: {error}"));
}

#[expect(
    clippy::panic,
    reason = "test fixture helper; clippy's test detection does not reach a \
              free function in an integration-test crate"
)]
fn managed_logs(directory: &Path) -> Vec<PathBuf> {
    let mut logs = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("cannot read session logs: {error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.starts_with("sweets-20") && name.ends_with(".log"))
        })
        .collect::<Vec<_>>();
    logs.sort();
    logs
}

#[expect(
    clippy::panic,
    reason = "test fixture helper; clippy's test detection does not reach a \
              free function in an integration-test crate"
)]
fn permission_mode(path: &Path) -> u32 {
    fs::symlink_metadata(path)
        .unwrap_or_else(|error| panic!("cannot inspect {}: {error}", path.display()))
        .mode()
        & 0o7777
}

#[expect(
    clippy::panic,
    reason = "test fixture helper; clippy's test detection does not reach a \
              free function in an integration-test crate"
)]
fn assert_success(result: &std::io::Result<Output>) {
    let output = result
        .as_ref()
        .unwrap_or_else(|error| panic!("launcher did not run: {error}"));
    assert!(
        output.status.success(),
        "launcher failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
