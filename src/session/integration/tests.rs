use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    path::Path,
    time::{Duration, Instant},
};

use super::{ProcessLauncher, ProcessTag, SessionManager, StartupPhase, session_slice_name};
use crate::session::{environment::ManagedEnvironment, inhibit::PowerKeyInhibitor};

#[test]
fn slice_name_is_display_specific_and_unit_safe() {
    assert_eq!(
        session_slice_name(OsStr::new("wayland-7/seat.1")),
        "sweets-session-wayland_7_seat_1.slice"
    );
}

#[test]
fn timed_out_optional_helpers_do_not_block_startup_or_refresh() {
    for (phase, tag) in [
        (StartupPhase::Resetting, ProcessTag::SessionReset),
        (
            StartupPhase::CleaningActivation,
            ProcessTag::ActivationCleanup,
        ),
    ] {
        let mut processes = ProcessLauncher::new(
            OsString::from("wayland-test"),
            &[],
            sweets_config::Config::default().cursor(),
        );
        assert!(processes.launch_helper(Path::new("sleep"), &[OsString::from("30")], tag,));
        let mut manager = manager_in_phase(phase);

        let next =
            manager.handle_timeout(Instant::now() + Duration::from_millis(1), &mut processes);
        assert!(next.is_none());
        assert_eq!(manager.phase, StartupPhase::Running);
        processes.shutdown_owned(Duration::from_millis(100));
    }
}

#[test]
fn timed_out_portal_refresh_does_not_block_startup() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    assert!(processes.launch_helper(
        Path::new("sleep"),
        &[OsString::from("30")],
        ProcessTag::PortalRefresh,
    ));
    let mut manager = manager_in_phase(StartupPhase::RefreshingPortals);

    let next = manager.handle_timeout(Instant::now() + Duration::from_millis(1), &mut processes);
    assert!(next.is_none());
    assert_eq!(manager.phase, StartupPhase::Running);
    processes.shutdown_owned(Duration::from_millis(100));
}

#[test]
fn stale_environment_cleanup_precedes_activation_and_target_start() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    let mut manager = manager_in_phase(StartupPhase::Pending);
    manager.systemctl = Some(Path::new("true").to_path_buf());
    manager.helper_deadline = None;
    manager.managed_environment = ManagedEnvironment::from_sets(
        [String::from("GTK_IM_MODULE")].into_iter().collect(),
        BTreeSet::new(),
    );

    manager.start(&mut processes);

    assert_eq!(manager.phase, StartupPhase::CleaningEnvironment);
    assert!(manager.helper_deadline.is_some());
    processes.shutdown_owned(Duration::from_millis(100));
}

#[test]
fn stale_environment_cleanup_combines_session_and_managed_names_without_duplicates() {
    let mut manager = manager_in_phase(StartupPhase::Pending);
    manager.managed_environment = ManagedEnvironment::from_sets(
        [
            String::from("SWAYSOCK"),
            String::from("SWEETS_TEST_REMOVED"),
        ]
        .into_iter()
        .collect(),
        BTreeSet::new(),
    );

    let config = sweets_config::load_source(
        Path::new("unset.lua"),
        b"sweets.unset_env(\"SWEETS_TEST_NEW\")",
    )
    .expect("fresh explicit removal");
    let processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        config.environment(),
        config.cursor(),
    );
    let names = manager.stale_environment_names(&processes);

    assert!(names.contains(&OsString::from("WAYFIRE_SOCKET")));
    assert!(names.contains(&OsString::from("GNOME_SETUP_DISPLAY")));
    assert!(names.contains(&OsString::from("KDE_FULL_SESSION")));
    assert!(names.contains(&OsString::from("SWEETS_TEST_REMOVED")));
    assert!(names.contains(&OsString::from("SWEETS_TEST_NEW")));
    assert_eq!(names.iter().filter(|name| *name == "SWAYSOCK").count(), 1);
}

#[test]
fn xwayland_display_refresh_waits_for_startup_then_runs_bounded() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    let mut manager = manager_in_phase(StartupPhase::Pending);
    manager.dbus_update = Some(Path::new("true").to_path_buf());
    manager.helper_deadline = None;

    manager.refresh_activation_environment(&mut processes);
    assert!(manager.activation_refresh_pending);
    assert_eq!(manager.phase, StartupPhase::Pending);

    manager.start_commands(&mut processes);
    assert!(!manager.activation_refresh_pending);
    assert_eq!(manager.phase, StartupPhase::RefreshingActivation);
    assert!(manager.helper_deadline.is_some());
    processes.shutdown_owned(Duration::from_millis(100));
}

fn manager_in_phase(phase: StartupPhase) -> SessionManager {
    SessionManager {
        phase,
        dbus_update: None,
        systemctl: None,
        systemd_run: None,
        slice: String::from("sweets-session-wayland_test.slice"),
        startup_commands: Vec::new(),
        managed_environment: ManagedEnvironment::load(
            false,
            &sweets_config::Config::default(),
            false,
        ),
        power_key: PowerKeyInhibitor::new(None, false, &sweets_config::Config::default()),
        helper_deadline: Some(Instant::now()),
        portal_refresh_ready: false,
        activation_refresh_pending: false,
    }
}

#[test]
fn activation_cleanup_precedes_import_and_preserves_the_latest_reload() {
    let mut fixture = ActivationFixture::new();
    let initial = fixture.config("sweets.env(\"SWEETS_TEST_PROBE\", \"old\")");
    fixture.processes.replace_environment(initial.environment());
    let mut manager = manager_in_phase(StartupPhase::Running);
    manager.systemctl = Some(fixture.root.join("cleanup"));
    manager.dbus_update = Some(fixture.root.join("import"));
    manager.helper_deadline = None;

    let unset = fixture.config("sweets.unset_env(\"SWEETS_TEST_PROBE\")");
    fixture.processes.replace_environment(unset.environment());
    manager.refresh_activation_environment(&mut fixture.processes);
    let replacement = fixture.config(
        "sweets.env(\"SWEETS_TEST_PROBE\", \"restored\"); sweets.unset_env(\"SWEETS_TEST_OTHER\")",
    );
    fixture
        .processes
        .replace_environment(replacement.environment());
    manager.refresh_activation_environment(&mut fixture.processes);

    let deadline = Instant::now() + Duration::from_secs(5);
    while manager.phase != StartupPhase::Running && Instant::now() < deadline {
        for exit in fixture.processes.reap_finished() {
            manager.handle_exit(exit, &mut fixture.processes);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(manager.phase, StartupPhase::Running);
    let log = std::fs::read_to_string(fixture.root.join("calls")).expect("helper calls");
    let calls = log
        .split("END\n")
        .filter(|call| !call.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 4, "{log}");
    assert_eq!(
        calls[0],
        "cleanup\n--user\nunset-environment\nSWEETS_TEST_PROBE\n"
    );
    assert!(calls[1].starts_with("import\n--systemd\n"), "{log}");
    assert!(calls[1].contains("\nSWEETS_TEST_PROBE\n"), "{log}");
    assert!(calls[1].ends_with("\nvalue=restored\n"), "{log}");
    assert_eq!(
        calls[2],
        "cleanup\n--user\nunset-environment\nSWEETS_TEST_OTHER\n"
    );
    assert!(calls[3].starts_with("import\n--systemd\n"), "{log}");
    assert!(calls[3].contains("\nSWEETS_TEST_PROBE\n"), "{log}");
    assert!(calls[3].ends_with("\nvalue=restored\n"), "{log}");
    assert_eq!(log.matches("SWEETS_TEST_OTHER").count(), 1, "{log}");
    assert_eq!(log.matches("restored").count(), 2, "{log}");
}

#[test]
fn a_timed_out_helpers_late_exit_cannot_finish_its_replacement() {
    use std::os::unix::process::ExitStatusExt;
    let mut fixture = ActivationFixture::new();
    let config = fixture.config("");
    fixture.processes.replace_environment(config.environment());
    assert!(fixture.processes.launch_helper(
        Path::new("sleep"),
        &[OsString::from("30")],
        ProcessTag::ActivationRefresh,
    ));
    let mut manager = manager_in_phase(StartupPhase::RefreshingActivation);
    manager.dbus_update = Some(fixture.root.join("import"));
    manager.activation_refresh_pending = true;
    manager.handle_timeout(
        Instant::now() + Duration::from_millis(1),
        &mut fixture.processes,
    );
    assert_eq!(manager.phase, StartupPhase::RefreshingActivation);

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut expired = None;
    // hold the replacement's completion to isolate the timed-out child's exit
    while expired.is_none() && Instant::now() < deadline {
        expired = fixture
            .processes
            .reap_finished()
            .into_iter()
            .find(|exit| exit.status.as_ref().and_then(ExitStatusExt::signal) == Some(9));
        std::thread::sleep(Duration::from_millis(2));
    }
    manager.handle_exit(
        expired.expect("timed-out helper exit"),
        &mut fixture.processes,
    );
    assert_eq!(manager.phase, StartupPhase::RefreshingActivation);
    assert!(manager.helper_deadline.is_some());
}

#[test]
fn stopping_apps_keep_their_time_unless_systemd_refused_the_stop_request() {
    for (systemctl, scoped, saved) in [
        (Some("true"), true, true),
        (Some("false"), true, false),
        (None, true, false),
        (None, false, true),
    ] {
        let mut fixture = ActivationFixture::new();
        let app = fixture.root.join("app");
        let config = fixture.config(&format!("sweets.exec_once({{ {app:?} }})"));
        let mut manager = manager_in_phase(StartupPhase::Running);
        manager.systemctl = systemctl.map(Into::into);
        manager.systemd_run = scoped.then(|| fixture.root.join("scope"));
        manager.startup_commands = config.startup_commands().to_vec();
        manager.start_commands(&mut fixture.processes);
        let appears = |name: &str, seconds| {
            let deadline = Instant::now() + Duration::from_secs(seconds);
            while !fixture.root.join(name).exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            fixture.root.join(name).exists()
        };
        assert!(appears("started", 5));

        let deadline = manager.begin_stop(&mut fixture.processes);
        while fixture.processes.portable_startups_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        manager.finish_stop(&mut fixture.processes);
        let limit = if saved { 5 } else { 2 };
        assert_eq!(
            appears("saved", limit),
            saved,
            "systemctl: {systemctl:?}, scoped: {scoped}"
        );
    }
}

struct ActivationFixture {
    root: std::path::PathBuf,
    processes: ProcessLauncher,
}

impl ActivationFixture {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let fixture = Self {
            root: std::env::temp_dir().join(format!(
                "sweets-activation-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed),
            )),
            processes: ProcessLauncher::new(
                OsString::from("wayland-test"),
                &[],
                sweets_config::Config::default().cursor(),
            ),
        };
        std::fs::create_dir(&fixture.root).expect("private helper directory");
        let shell = std::process::Command::new("sh")
            .args(["-c", "command -v sh"])
            .output()
            .expect("resolve shell");
        assert!(shell.status.success());
        let shell = String::from_utf8(shell.stdout).expect("shell path");
        let root = fixture.root.display();
        for (name, body) in [
            (
                "cleanup",
                r#"printf '%s\n' cleanup "$@" END >> "$SWEETS_TEST_HELPER_LOG""#.to_owned(),
            ),
            // the real helper also takes the values from its environment
            (
                "import",
                r#"printf '%s\n' import "$@" "value=$SWEETS_TEST_PROBE" END >> "$SWEETS_TEST_HELPER_LOG""#
                    .to_owned(),
            ),
            (
                "scope",
                r#"while [ "$1" != -- ]; do shift; done; shift; exec "$@""#.to_owned(),
            ),
            (
                "app",
                format!("trap '' TERM; echo > {root}/started; sleep 1; echo > {root}/saved"),
            ),
        ] {
            let path = fixture.root.join(name);
            std::fs::write(&path, format!("#!{}\n{body}\n", shell.trim())).expect("write helper");
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
                .expect("executable helper");
        }
        fixture
    }

    fn config(&self, source: &str) -> sweets_config::Config {
        let source = format!(
            "sweets.env(\"SWEETS_TEST_HELPER_LOG\", {:?})\n{source}",
            self.root.join("calls")
        );
        sweets_config::load_source(Path::new("activation.lua"), source.as_bytes())
            .expect("helper config")
    }
}

impl Drop for ActivationFixture {
    fn drop(&mut self) {
        self.processes.shutdown_owned(Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
