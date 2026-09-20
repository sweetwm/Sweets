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
fn timed_out_optional_helper_advances_to_startup() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    assert!(processes.launch_helper(
        Path::new("/usr/bin/sleep"),
        &[OsString::from("30")],
        ProcessTag::SessionReset,
    ));
    let mut manager = manager_in_phase(StartupPhase::Resetting);

    let next = manager.handle_timeout(Instant::now() + Duration::from_millis(1), &mut processes);
    assert!(next.is_none());
    assert_eq!(manager.phase, StartupPhase::Running);
    processes.shutdown_owned(Duration::ZERO, Duration::from_millis(100));
}

#[test]
fn timed_out_portal_refresh_does_not_block_startup() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    assert!(processes.launch_helper(
        Path::new("/usr/bin/sleep"),
        &[OsString::from("30")],
        ProcessTag::PortalRefresh,
    ));
    let mut manager = manager_in_phase(StartupPhase::RefreshingPortals);

    let next = manager.handle_timeout(Instant::now() + Duration::from_millis(1), &mut processes);
    assert!(next.is_none());
    assert_eq!(manager.phase, StartupPhase::Running);
    processes.shutdown_owned(Duration::ZERO, Duration::from_millis(100));
}

#[test]
fn stale_environment_cleanup_precedes_activation_and_target_start() {
    let mut processes = ProcessLauncher::new(
        OsString::from("wayland-test"),
        &[],
        sweets_config::Config::default().cursor(),
    );
    let mut manager = manager_in_phase(StartupPhase::Pending);
    manager.systemctl = Some(Path::new("/usr/bin/true").to_path_buf());
    manager.helper_deadline = None;
    manager.managed_environment = ManagedEnvironment::from_sets(
        [String::from("GTK_IM_MODULE")].into_iter().collect(),
        BTreeSet::new(),
    );

    manager.start(&mut processes);

    assert_eq!(manager.phase, StartupPhase::CleaningEnvironment);
    assert!(manager.helper_deadline.is_some());
    processes.shutdown_owned(Duration::ZERO, Duration::from_millis(100));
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

    let names = manager.stale_environment_names();

    assert!(names.contains(&OsString::from("WAYFIRE_SOCKET")));
    assert!(names.contains(&OsString::from("GNOME_SETUP_DISPLAY")));
    assert!(names.contains(&OsString::from("KDE_FULL_SESSION")));
    assert!(names.contains(&OsString::from("SWEETS_TEST_REMOVED")));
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
    manager.dbus_update = Some(Path::new("/usr/bin/true").to_path_buf());
    manager.helper_deadline = None;

    manager.refresh_activation_environment(&mut processes);
    assert!(manager.activation_refresh_pending);
    assert_eq!(manager.phase, StartupPhase::Pending);

    manager.start_commands(&mut processes);
    assert!(!manager.activation_refresh_pending);
    assert_eq!(manager.phase, StartupPhase::RefreshingActivation);
    assert!(manager.helper_deadline.is_some());
    processes.shutdown_owned(Duration::ZERO, Duration::from_millis(100));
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
