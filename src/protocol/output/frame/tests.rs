use std::time::Duration;

use smithay::output::{Output, PhysicalProperties, Subpixel};
use sweets_ipc::{CursorPlane, PrimaryPlane};

use super::OutputFrameState;
use crate::frame::PlaneAssignment;

fn output() -> Output {
    Output::new(
        "DP-1".to_owned(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Sweets".to_owned(),
            model: "Test".to_owned(),
            serial_number: "Test".to_owned(),
        },
    )
}

#[test]
fn scanout_counts_only_completed_native_frames() {
    let name = "DP-1";
    let output = output();
    let mut frame = OutputFrameState::new(&output);
    let first = Duration::from_millis(17);
    frame.submitted(name, Duration::ZERO, false);
    let snapshot = frame.snapshot(&output, first);
    assert_eq!(snapshot.primary_plane, None);
    assert_eq!(snapshot.cursor_plane, None);
    assert_eq!(snapshot.direct_scanout_frames, None);

    let composited = PlaneAssignment {
        primary: PrimaryPlane::Composited,
        cursor: Some(CursorPlane::Software),
    };
    frame.presented(name, first, Some(1), Some(composited), false);
    let snapshot = frame.snapshot(&output, first);
    assert_eq!(snapshot.primary_plane, Some(PrimaryPlane::Composited));
    assert_eq!(snapshot.cursor_plane, Some(CursorPlane::Software));
    assert_eq!(snapshot.direct_scanout_frames, Some(0));

    let direct = PlaneAssignment {
        primary: PrimaryPlane::DirectScanout,
        cursor: Some(CursorPlane::Hardware),
    };
    let second = Duration::from_millis(34);
    frame.presented(name, second, Some(2), Some(direct), false);
    let snapshot = frame.snapshot(&output, second);
    assert_eq!(snapshot.primary_plane, Some(PrimaryPlane::DirectScanout));
    assert_eq!(snapshot.cursor_plane, Some(CursorPlane::Hardware));
    assert_eq!(snapshot.direct_scanout_frames, Some(1));

    let third = Duration::from_millis(51);
    frame.presented(
        name,
        third,
        Some(3),
        Some(PlaneAssignment {
            cursor: None,
            ..composited
        }),
        false,
    );
    frame.schedule_no_damage(name, third);
    assert!(frame.timer_fired(frame.timer_generation));
    frame.set_active(name, false);
    let snapshot = frame.snapshot(&output, third);
    assert!(!snapshot.active);
    assert_eq!(snapshot.primary_plane, Some(PrimaryPlane::Composited));
    assert_eq!(snapshot.cursor_plane, None);
    assert_eq!(snapshot.direct_scanout_frames, Some(1));
}

#[test]
fn async_flips_advance_callbacks_without_seeding_refresh_or_releasing_fifo() {
    let output = output();
    let mut frame = OutputFrameState::new(&output);
    let at = Duration::from_secs(5);
    let sync_before = at - frame.refresh_interval();
    frame.submitted("DP-1", sync_before, false);
    assert!(!frame.presented("DP-1", sync_before, Some(98), None, false));
    let async_done = at + Duration::from_millis(2);
    frame.submitted("DP-1", at, true);
    assert!(!frame.presented("DP-1", async_done, Some(99), None, true));
    let observation = frame.snapshot(&output, async_done);
    assert_eq!(observation.callback_sequence, 2);
    assert_eq!(observation.last_submitted_ns, Some(super::nanos(at)));
    assert_eq!(observation.last_presented_ns, None);
    assert_eq!(observation.last_presentation_sequence, None);
    assert_eq!(
        frame.target(async_done),
        async_done + frame.refresh_interval()
    );

    let sync_done = at + frame.refresh_interval();
    frame.submitted("DP-1", async_done, false);
    assert!(frame.awaiting_synchronized_completion);
    assert!(frame.presented("DP-1", sync_done, Some(100), None, false));
    assert!(!frame.awaiting_synchronized_completion);
    assert_eq!(
        frame.target(sync_done),
        sync_done + frame.refresh_interval()
    );
}
