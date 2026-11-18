use std::time::Duration;

use smithay::output::{Output, PhysicalProperties, Subpixel};
use sweets_ipc::{CursorPlane, PrimaryPlane};

use super::OutputFrameState;
use crate::frame::PlaneAssignment;

#[test]
fn scanout_counts_only_completed_native_frames() {
    let name = "DP-1";
    let output = Output::new(
        name.to_owned(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Sweets".to_owned(),
            model: "Test".to_owned(),
            serial_number: "Test".to_owned(),
        },
    );
    let mut frame = OutputFrameState::new(&output);
    let first = Duration::from_millis(17);
    frame.submitted(name, Duration::ZERO);
    let snapshot = frame.snapshot(&output, first);
    assert_eq!(snapshot.primary_plane, None);
    assert_eq!(snapshot.cursor_plane, None);
    assert_eq!(snapshot.direct_scanout_frames, None);

    let composited = PlaneAssignment {
        primary: PrimaryPlane::Composited,
        cursor: Some(CursorPlane::Software),
    };
    frame.presented(name, first, Some(1), Some(composited));
    let snapshot = frame.snapshot(&output, first);
    assert_eq!(snapshot.primary_plane, Some(PrimaryPlane::Composited));
    assert_eq!(snapshot.cursor_plane, Some(CursorPlane::Software));
    assert_eq!(snapshot.direct_scanout_frames, Some(0));

    let direct = PlaneAssignment {
        primary: PrimaryPlane::DirectScanout,
        cursor: Some(CursorPlane::Hardware),
    };
    let second = Duration::from_millis(34);
    frame.presented(name, second, Some(2), Some(direct));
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
