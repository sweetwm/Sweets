use std::{
    ffi::{OsStr, OsString},
    path::Path,
    time::{Duration, Instant},
};

use super::{ProcessLauncher, ProcessTag, SessionManager, StartupPhase, session_slice_name};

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

fn manager_in_phase(phase: StartupPhase) -> SessionManager {
    SessionManager {
        phase,
        dbus_update: None,
        systemctl: None,
        systemd_run: None,
        slice: String::from("sweets-session-wayland_test.slice"),
        startup_commands: Vec::new(),
        helper_deadline: Some(Instant::now()),
        portal_refresh_ready: false,
    }
}
