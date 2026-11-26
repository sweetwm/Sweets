use sweets_config::LayoutKind;

use super::{OUTPUT, left_edge, open, rect, strip_desktop};
use crate::desktop::{ColumnSide, DesktopState, Direction, OutputDescriptor, TiledMoveAnchor};
use crate::layout::LayoutRect;

const RIGHT: LayoutRect = LayoutRect {
    location: (1000, 0),
    size: (1000, 600),
};

const FAR_RIGHT: LayoutRect = LayoutRect {
    location: (2000, 0),
    size: (1000, 600),
};

/// two side-by-side monitors, each showing a scrolling workspace with the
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
    assert!(desktop.move_focused_to_output(
        Direction::Right,
        crate::desktop::OutputMoveWorkspace::Visible
    ));
    // after the focused column, whichever edge it crossed, and shown whole
    assert_eq!(left_edge(&desktop, far[0]), 1000);
    assert_eq!(left_edge(&desktop, second), 1500);
    assert_eq!(rect(&desktop, second).size.1, 600);
    assert!(!desktop.is_visible(far[1]));

    assert!(desktop.focus_output(Direction::Left));
    desktop.focus(first);
    assert_eq!(desktop.focused(), Some(first));
    assert!(desktop.move_focused_to_output(
        Direction::Right,
        crate::desktop::OutputMoveWorkspace::Visible
    ));
    // beside its old column mate, still its own column, and scrolled to
    assert_eq!(rect(&desktop, first).size.1, 600);
    assert_eq!(rect(&desktop, second).size.1, 600);
    assert_eq!(left_edge(&desktop, first), 1500);
    assert_eq!(left_edge(&desktop, second), 1000);
}

#[test]
fn a_return_through_a_third_output_restores_the_scrolling_slot_it_left() {
    let mut desktop = strip_desktop();
    desktop.sync_outputs(vec![
        OutputDescriptor::test("left", OUTPUT),
        OutputDescriptor::test("middle", RIGHT),
        OutputDescriptor::test("right", FAR_RIGHT),
    ]);
    assert!(desktop.focus_output(Direction::Right));
    assert!(desktop.focus_output(Direction::Right));
    assert!(desktop.set_layout(LayoutKind::Scrolling));
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    let travelling = views[0];
    assert!(desktop.focus_and_reveal(travelling));
    let home = desktop
        .workspace_for_view(travelling)
        .unwrap_or_else(|| panic!("the mapped view has a workspace"));
    let before = desktop
        .workspace(home)
        .map(|workspace| workspace.tiled_order.clone())
        .unwrap_or_else(|| panic!("the scrolling workspace exists"));

    for direction in [
        Direction::Left,
        Direction::Right,
        Direction::Left,
        Direction::Left,
        Direction::Right,
        Direction::Right,
    ] {
        let source = desktop.output_name_for_view(travelling).map(str::to_owned);
        let geometry = super::geometry(&desktop, &[travelling]);
        assert!(desktop.move_focused(direction, &geometry, true));
        assert_ne!(desktop.output_name_for_view(travelling), source.as_deref());
    }

    let after = desktop
        .workspace(home)
        .map(|workspace| workspace.tiled_order.clone())
        .unwrap_or_else(|| panic!("the scrolling workspace exists"));
    assert_eq!(after, before);
}

#[test]
fn focus_crossing_back_onto_a_strip_returns_to_the_stacked_member_it_left() {
    let mut desktop = two_strips();
    let home = open(&mut desktop);
    assert!(desktop.focus_output(Direction::Right));
    let far = (0..3).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    desktop.focus(far[1]);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert_eq!(rect(&desktop, far[1]).size.1, 300);
    assert_eq!(desktop.focused(), Some(far[1]));

    let mut views = far.clone();
    views.push(home);
    let shown = super::geometry(&desktop, &views);
    assert!(desktop.focus_direction(Direction::Left, &shown, true));
    assert_eq!(desktop.focused(), Some(home));

    let shown = super::geometry(&desktop, &views);
    assert!(desktop.focus_direction(Direction::Right, &shown, true));
    assert_eq!(desktop.focused(), Some(far[1]));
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
fn a_drop_on_another_strip_joins_the_column_under_it_or_starts_one_at_its_edge() {
    for (x, joins) in [(1750.0, true), (1990.0, false)] {
        let mut desktop = two_strips();
        let entering = open(&mut desktop);
        assert!(desktop.focus_output(Direction::Right));
        let far = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
        // shown: the third and fourth columns, the strip's start well off screen
        assert_eq!(left_edge(&desktop, far[2]), 1000);
        assert!(desktop.focus_output(Direction::Left));

        let grab = desktop
            .begin_tiled_move(entering, TiledMoveAnchor::Preserve)
            .unwrap_or_else(|| panic!("a tiled window starts a move"));
        assert!(desktop.update_tiled_move(&grab, (1500, 0)));
        let finish = desktop.finish_tiled_move(&grab, (x, 450.0), None);
        assert!(finish.is_some_and(|finish| finish.workspace_changed));

        let dropped = rect(&desktop, entering);
        let last = rect(&desktop, far[3]);
        if joins {
            // below the member it was let go over in the same column
            assert_eq!((dropped.location, dropped.size), ((1500, 300), (500, 300)));
            assert_eq!(last.size.1, 300);
        } else {
            assert_eq!(dropped.location.0, 1500, "the new last column is shown");
            assert_eq!(last.location.0, 1000);
            assert_eq!(last.size.1, 600);
        }
    }
}
