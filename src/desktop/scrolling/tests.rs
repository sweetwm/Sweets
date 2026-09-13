use sweets_config::{ColumnWidth, LayoutKind, NarrowStrip, ScrollingConfig, SingleColumn};

use crate::desktop::{ColumnSide, DesktopState, Direction, OutputDescriptor, ViewId};
use crate::layout::{LayoutGaps, LayoutRect};

const OUTPUT: LayoutRect = LayoutRect {
    location: (0, 0),
    size: (1000, 600),
};

fn strip_desktop() -> DesktopState {
    let mut desktop = DesktopState::default();
    desktop.update_layout_config(None, None, None, Some(LayoutGaps::default()), None, None);
    desktop.sync_outputs(vec![OutputDescriptor::test("test", OUTPUT)]);
    desktop.replace_scrolling(ScrollingConfig::new(
        ColumnWidth::Proportion(5_000),
        SingleColumn::Fill,
        NarrowStrip::Center,
    ));
    assert!(desktop.set_layout(LayoutKind::Scrolling));
    desktop
}

fn open(desktop: &mut DesktopState) -> ViewId {
    let id = desktop
        .create_view(false)
        .unwrap_or_else(|| panic!("a view id is available"));
    assert!(desktop.map_view(id));
    id
}

fn left_edge(desktop: &DesktopState, id: ViewId) -> i32 {
    desktop
        .target(id)
        .unwrap_or_else(|| panic!("a mapped view has a target"))
        .location
        .0
}

#[test]
fn a_new_window_opens_after_the_focused_column_and_is_shown() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    // view follows each focused map to the strips end
    assert_eq!(left_edge(&desktop, third), 500);
    assert!(!desktop.is_visible(first));
    assert!(desktop.is_occluded_by_layout(first));

    assert!(desktop.focus_and_reveal(first));
    assert_eq!(left_edge(&desktop, first), 0);
    let inserted = open(&mut desktop);
    // between the first and second column, shown without scrolling
    assert_eq!(left_edge(&desktop, first), 0);
    assert_eq!(left_edge(&desktop, inserted), 500);
    assert_eq!(left_edge(&desktop, second), 1000);
    assert!(desktop.is_visible(inserted) && !desktop.is_visible(second));
}

#[test]
fn removing_a_column_before_the_anchor_leaves_the_shown_columns_in_place() {
    let mut desktop = strip_desktop();
    let views = (0..6).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(views[2]));
    assert_eq!(left_edge(&desktop, views[2]), 0);

    assert!(desktop.unmap_view(views[0]));
    assert_eq!(left_edge(&desktop, views[2]), 0, "the anchor column moved");
    assert_eq!(left_edge(&desktop, views[3]), 500);

    // removing anchor itself keeps the viewport where it was
    assert!(desktop.unmap_view(views[2]));
    let focused = desktop
        .focused()
        .unwrap_or_else(|| panic!("focus is repaired"));
    assert!(desktop.is_visible(focused));
}

#[test]
fn only_a_settled_strip_view_is_confined_to_its_output() {
    let mut desktop = strip_desktop();
    let strip = open(&mut desktop);
    assert!(desktop.presentation_is_output_confined(strip));
    assert!(desktop.set_layout(LayoutKind::Tile));
    assert!(!desktop.presentation_is_output_confined(strip));
}

#[test]
fn reconciliation_is_idempotent() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(views[1]));
    let before = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    let workspace = desktop
        .workspace_for_view(views[0])
        .unwrap_or_else(|| panic!("mapped"));
    desktop.retile_workspace(workspace);
    desktop.retile_workspace(workspace);
    let after = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    assert_eq!(before, after);
}

fn rect(desktop: &DesktopState, id: ViewId) -> LayoutRect {
    desktop
        .target(id)
        .unwrap_or_else(|| panic!("a mapped view has a target"))
}

#[test]
fn consume_stacks_a_lone_window_and_expel_takes_it_back_out() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert!(desktop.focus_and_reveal(second));

    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert_eq!(desktop.focused(), Some(second));
    // joins the bottom of the left column and shares its lane height
    assert_eq!(rect(&desktop, first), LayoutRect::new((0, 0), (500, 300)));
    assert_eq!(
        rect(&desktop, second),
        LayoutRect::new((0, 300), (500, 300))
    );
    assert_eq!(left_edge(&desktop, third), 500);

    // stacked window leaves toward the side asked for, as a column of its own
    assert!(desktop.consume_or_expel(ColumnSide::Right));
    assert_eq!(rect(&desktop, first), LayoutRect::new((0, 0), (500, 600)));
    assert_eq!(
        rect(&desktop, second),
        LayoutRect::new((500, 0), (500, 600))
    );
    assert!(desktop.focus_and_reveal(third));
    assert!(left_edge(&desktop, third) > left_edge(&desktop, second));

    // lone window at the strips start has nothing to join
    assert!(desktop.focus_and_reveal(first));
    assert!(!desktop.consume_or_expel(ColumnSide::Left));
}

#[test]
fn moving_a_column_carries_every_member_including_a_minimized_one() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    // column of views 0, 1 and 2 beside view 3
    assert!(desktop.focus_and_reveal(views[1]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.focus_and_reveal(views[2]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    // bottom member lies outside the columns laid-out span while minimized
    assert!(desktop.set_minimized(views[2], true));

    assert!(desktop.focus_and_reveal(views[0]));
    assert!(desktop.move_column(ColumnSide::Right));
    assert!(!desktop.move_column(ColumnSide::Right));
    assert!(left_edge(&desktop, views[3]) < left_edge(&desktop, views[0]));
    assert_eq!(left_edge(&desktop, views[0]), left_edge(&desktop, views[1]));
    assert!(
        desktop.is_visible(views[0]),
        "the moved column is not revealed"
    );

    // restored member lands back at the bottom of its column
    assert!(desktop.set_minimized(views[2], false));
    let column = [views[0], views[1], views[2]].map(|id| rect(&desktop, id));
    assert!(
        column
            .iter()
            .all(|slot| slot.location.0 == column[0].location.0)
    );
    assert_eq!(column.map(|slot| slot.location.1), [0, 200, 400]);

    // floating a member and tiling it again returns it to its place too
    assert!(desktop.set_view_floating(views[1], true, (200, 100)));
    assert_eq!(rect(&desktop, views[2]).location.1, 300);
    assert!(desktop.set_view_floating(views[1], false, (200, 100)));
    let column = [views[0], views[1], views[2]].map(|id| rect(&desktop, id));
    assert_eq!(column.map(|slot| slot.location.1), [0, 200, 400]);
}

#[test]
fn directional_focus_and_moves_follow_columns_rather_than_geometry() {
    let mut desktop = strip_desktop();
    let top = open(&mut desktop);
    let bottom = open(&mut desktop);
    let beside = open(&mut desktop);
    assert!(desktop.focus_and_reveal(bottom));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.focus_and_reveal(top));

    // column's most recent member answers for it, whichever one is in line
    assert!(desktop.focus_direction(Direction::Right, &[], false));
    assert_eq!(desktop.focused(), Some(beside));
    assert!(desktop.focus_direction(Direction::Left, &[], false));
    assert_eq!(desktop.focused(), Some(top));
    // nothing above the column's top, and no monitor to fall back to
    assert!(!desktop.focus_direction(Direction::Up, &[], false));

    assert!(desktop.move_focused(Direction::Down, &[], false));
    assert_eq!(rect(&desktop, top).location, (0, 300));
    assert_eq!(rect(&desktop, bottom).location, (0, 0));
    assert!(!desktop.move_focused(Direction::Down, &[], false));

    // sideways move of a stacked window leaves its column
    assert!(desktop.move_focused(Direction::Left, &[], false));
    assert_eq!(rect(&desktop, top).size, (500, 600));
    assert_eq!(rect(&desktop, bottom).size, (500, 600));
    assert!(left_edge(&desktop, top) < left_edge(&desktop, bottom));
}
