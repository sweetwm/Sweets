use super::{open, strip_desktop_with};
use crate::desktop::CycleDirection;

#[test]
fn free_pan_keeps_focus_clamps_and_rejects_a_rotated_lane() {
    for direction in ["right", "left", "up", "down"] {
        let mut desktop = strip_desktop_with(&format!(
            r#"direction = "{direction}", drag_edge_scroll = true"#
        ));
        let views = (0..6).map(|_| open(&mut desktop)).collect::<Vec<_>>();
        desktop.focus_and_reveal(views[0]);
        let (gesture, _) = desktop.drag_strip("test").expect("enabled strip");
        assert!(!desktop.strip_can_pan(gesture, -1));
        assert!(desktop.strip_can_pan(gesture, 1));
        assert!(desktop.update_strip_gesture(gesture, 100_000.0));
        assert_eq!(desktop.focused(), Some(views[0]));
        assert!(desktop.is_visible(views[5]));
        let (end, _) = desktop.drag_strip("test").expect("end camera");
        assert!(!desktop.strip_can_pan(end, 1));
        assert!(desktop.strip_can_pan(end, -1));
        assert!(!desktop.strip_gesture_would_pan(gesture, 100_000.0));
        assert!(desktop.strip_gesture_would_pan(gesture, 100.0));
        assert!(desktop.cancel_strip_gesture(gesture));
        assert!(desktop.is_visible(views[0]));
        desktop.cycle_strip_direction(gesture.workspace, CycleDirection::Next);
        assert!(!desktop.update_strip_gesture(gesture, 100.0));
    }
}
