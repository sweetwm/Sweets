use sweets_config::LayoutKind;

use super::{OUTPUT, left_edge, open, rect, strip_desktop};
use crate::desktop::{ColumnSide, DesktopState, Direction, OutputDescriptor};
use crate::layout::LayoutRect;

const RIGHT: LayoutRect = LayoutRect {
    location: (1000, 0),
    size: (1000, 600),
};

/// two side-by-side monitors, each showing a scrolling workspace, with the
/// left one selected
fn two_strips() -> DesktopState {
    let mut desktop = strip_desktop();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", OUTPUT),
        OutputDescriptor::test("right", RIGHT),
    ]);
    assert!(desktop.focus_output(Direction::Right));
    assert!(desktop.set_layout(LayoutKind::Scrolling));
    assert!(desktop.focus_output(Direction::Left));
    desktop
}

#[test]
fn an_arrival_is_a_column_of_its_own_after_the_focused_column_and_is_shown() {
    let mut desktop = two_strips();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    // one column holding both, so the two share an id
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert_eq!(rect(&desktop, second).size.1, 300);

    assert!(desktop.focus_output(Direction::Right));
    let far = (0..3).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(far[0]));
    assert_eq!(left_edge(&desktop, far[0]), 1000);

    assert!(desktop.focus_output(Direction::Left));
    desktop.focus(second);
    assert_eq!(desktop.focused(), Some(second));
    assert!(desktop.move_focused_to_output(Direction::Right));
    // after the focused column, whichever edge it crossed, and shown whole
    assert_eq!(left_edge(&desktop, far[0]), 1000);
    assert_eq!(left_edge(&desktop, second), 1500);
    assert_eq!(rect(&desktop, second).size.1, 600);
    assert!(!desktop.is_visible(far[1]));

    assert!(desktop.focus_output(Direction::Left));
    desktop.focus(first);
    assert_eq!(desktop.focused(), Some(first));
    assert!(desktop.move_focused_to_output(Direction::Right));
    // beside its old column mate, still its own column, and scrolled to
    assert_eq!(rect(&desktop, first).size.1, 600);
    assert_eq!(rect(&desktop, second).size.1, 600);
    assert_eq!(left_edge(&desktop, first), 1500);
    assert_eq!(left_edge(&desktop, second), 1000);
}

#[test]
fn a_narrower_work_area_keeps_the_focused_column_shown() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    // the view is anchored on the last column, half a lane before it
    assert_eq!(left_edge(&desktop, views[3]), 500);

    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (600, 600)),
    )]);
    // the anchor offset alone would leave it at 500, hanging past 600
    let focused = rect(&desktop, views[3]);
    assert_eq!(focused.size.0, 300);
    assert!(
        focused.location.0 >= 0 && focused.location.0 + focused.size.0 <= 600,
        "focused column {focused:?} is not inside the narrower lane"
    );
}

#[test]
fn a_prospective_column_is_placed_through_the_camera() {
    let mut desktop = two_strips();
    let entering = open(&mut desktop);
    assert!(desktop.focus_output(Direction::Right));
    let far = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    // shown: the third and fourth columns, the strip's start well off screen
    assert_eq!(left_edge(&desktop, far[2]), 1000);
    let workspace = desktop
        .workspace_for_view(far[0])
        .unwrap_or_else(|| panic!("a mapped view has a workspace"));
    // a point near the output's right edge lies past the last shown column
    let index = desktop.prospective_index_at(workspace, entering, (1990.0, 300.0), 0);
    assert_eq!(index, Some(4));
}
