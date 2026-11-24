use sweets_config::{ColumnWidth, LayoutKind, NarrowStrip, ScrollingConfig, SingleColumn};

use crate::desktop::{
    ColumnCenter, ColumnMove, ColumnSide, ColumnSizing, CycleDirection, DesktopState, Direction,
    OutputDescriptor, ResizeAxis, ResizeDirection, RevealIntent, ViewId, WindowSizeHints,
};
use crate::layout::{LayoutGaps, LayoutRect};

mod direction;
mod floating;
mod member;
mod migration;
mod outputs;
mod pan;
mod tabs;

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

#[test]
fn direct_strip_gesture_reverses_and_cancel_restores_the_start() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    let start = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    let gesture = desktop
        .begin_strip_gesture("test")
        .unwrap_or_else(|| panic!("scrolling output should accept direct manipulation"));
    assert!(desktop.update_strip_gesture(gesture, -180.0));
    let moved = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    assert_ne!(moved, start);
    assert!(desktop.update_strip_gesture(gesture, -60.0));
    assert!(desktop.cancel_strip_gesture(gesture));
    let restored = views
        .iter()
        .map(|id| desktop.target(*id))
        .collect::<Vec<_>>();
    assert_eq!(restored, start);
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
    let movement = ColumnMove::Step(ColumnSide::Right);
    let plan = desktop
        .plan_column_move(movement)
        .expect("column can move right");
    assert!(desktop.move_column(plan));
    assert!(desktop.plan_column_move(movement).is_none());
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
fn rotating_a_strip_rolls_whole_columns_and_keeps_their_minimized_members() {
    let mut desktop = strip_desktop();
    let views = (0..4).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    // column of views 0, 1 and 2 beside view 3
    assert!(desktop.focus_and_reveal(views[1]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.focus_and_reveal(views[2]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    // bottom member lies outside the columns laid-out span while minimized
    assert!(desktop.set_minimized(views[2], true));

    assert!(desktop.focus_and_reveal(views[3]));
    assert!(desktop.rotate_stack(CycleDirection::Next));
    assert_eq!(desktop.focused(), Some(views[3]), "rotation moved focus");
    // the lone column led the strip, so the stacked one now follows it
    assert_eq!(left_edge(&desktop, views[3]), 0);
    assert_eq!(left_edge(&desktop, views[0]), 500);
    assert_eq!(left_edge(&desktop, views[1]), 500);

    // the column kept its dormant member rather than splitting around it
    assert!(desktop.set_minimized(views[2], false));
    let column = [views[0], views[1], views[2]].map(|id| rect(&desktop, id));
    assert_eq!(column.map(|slot| slot.location.0), [500, 500, 500]);
    assert_eq!(column.map(|slot| slot.location.1), [0, 200, 400]);

    assert!(desktop.rotate_stack(CycleDirection::Previous));
    assert_eq!(left_edge(&desktop, views[0]), 0);
    assert_eq!(left_edge(&desktop, views[3]), 500);
}

#[test]
fn order_move_swaps_columns_and_carries_a_minimized_end_member() {
    let mut desktop = strip_desktop();
    let views = (0..5).map(|_| open(&mut desktop)).collect::<Vec<_>>();
    assert!(desktop.focus_and_reveal(views[1]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.focus_and_reveal(views[2]));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.set_minimized(views[2], true));
    assert!(desktop.focus_and_reveal(views[3]));

    assert!(desktop.move_cycled_tile(CycleDirection::Next));
    assert_eq!(desktop.focused(), Some(views[3]));
    assert!(desktop.set_minimized(views[2], false));
    assert_eq!(
        desktop.tiled_order(),
        vec![views[0], views[1], views[2], views[4], views[3]]
    );
    assert_eq!(left_edge(&desktop, views[0]), left_edge(&desktop, views[2]));

    assert!(desktop.move_cycled_tile(CycleDirection::Previous));
    assert_eq!(desktop.tiled_order(), views);
    assert_eq!(desktop.focused(), Some(views[3]));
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

fn width(desktop: &DesktopState, id: ViewId) -> i32 {
    rect(desktop, id).size.0
}

#[test]
fn a_width_step_keeps_the_leading_edge_and_stops_at_a_minimum_width() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    let _fourth = open(&mut desktop);
    assert!(desktop.focus_and_reveal(second));
    assert_eq!(left_edge(&desktop, second), 0);

    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert_eq!(
        (left_edge(&desktop, second), width(&desktop, second)),
        (0, 400)
    );
    assert_eq!(left_edge(&desktop, third), 400);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    // the anchor column's leading edge holds while later columns make room
    assert_eq!(
        (left_edge(&desktop, second), width(&desktop, second)),
        (0, 600)
    );
    assert_eq!(left_edge(&desktop, third), 600);
    assert_eq!(width(&desktop, first), 500, "a neighbour paid for the step");

    assert!(desktop.set_size_hints(
        second,
        WindowSizeHints {
            minimum: Some((550, 0)),
            ..Default::default()
        },
    ));
    // the hint is a content size, so the border comes on top
    let minimum = 550 + 2 * desktop.border_width(second);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert_eq!(width(&desktop, second), minimum);
    // nothing left to give, so nothing changes and nothing is reported
    assert!(!desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert_eq!(width(&desktop, second), minimum);
}

#[test]
fn full_width_remembers_the_width_an_explicit_step_then_replaces() {
    let mut desktop = strip_desktop();
    let _first = open(&mut desktop);
    // a lone column already fills the lane, so the toggle must not stay armed
    assert!(!desktop.size_column(ColumnSizing::ToggleFullWidth));
    let second = open(&mut desktop);
    assert_eq!(width(&desktop, second), 500);
    assert!(desktop.size_column(ColumnSizing::ToggleFullWidth));
    assert_eq!(width(&desktop, second), 1000);
    assert!(desktop.is_visible(second));
    assert!(desktop.size_column(ColumnSizing::ToggleFullWidth));
    assert_eq!(width(&desktop, second), 500);

    assert!(desktop.size_column(ColumnSizing::ToggleFullWidth));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert_eq!(width(&desktop, second), 900);
    assert!(desktop.size_column(ColumnSizing::ToggleFullWidth));
    assert!(desktop.size_column(ColumnSizing::ToggleFullWidth));
    assert_eq!(
        width(&desktop, second),
        900,
        "the step replaced the remembered width"
    );

    // the default presets walk from the nearest one, 1.0
    assert!(desktop.size_column(ColumnSizing::Cycle(CycleDirection::Next)));
    assert_eq!(width(&desktop, second), 333);
    assert!(desktop.size_column(ColumnSizing::Cycle(CycleDirection::Previous)));
    assert_eq!(width(&desktop, second), 1000);
}

#[test]
fn expanding_fills_the_view_and_heights_trade_inside_a_column() {
    let mut desktop = strip_desktop();
    let _first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    // the strip's end holds the view: first in part, then second and third whole
    assert_eq!(left_edge(&desktop, second), 200);
    assert!(desktop.focus_and_reveal(second));
    assert!(desktop.size_column(ColumnSizing::Expand));
    assert_eq!(
        (left_edge(&desktop, second), width(&desktop, second)),
        (0, 700)
    );
    assert_eq!(left_edge(&desktop, third), 700);
    assert!(!desktop.size_column(ColumnSizing::Expand));

    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.focus_and_reveal(third));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    // the consumed window takes its new column's width
    assert_eq!(width(&desktop, third), 700);
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    let (top, bottom) = (rect(&desktop, second), rect(&desktop, third));
    assert!(bottom.size.1 > top.size.1);
    assert_eq!(top.size.1 + bottom.size.1, 600);
}

#[test]
fn a_reload_resizes_only_the_columns_that_follow_the_configured_width() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert!(desktop.replace_scrolling(ScrollingConfig::new(
        ColumnWidth::Proportion(3_000),
        SingleColumn::Fill,
        NarrowStrip::Center,
    )));
    assert_eq!(width(&desktop, first), 300);
    assert_eq!(width(&desktop, second), 300);
    assert_eq!(width(&desktop, third), 400);
}

/// every mapped view's target, as the directional resolver is given it
fn geometry(desktop: &DesktopState, views: &[ViewId]) -> Vec<(ViewId, LayoutRect)> {
    views
        .iter()
        .filter_map(|id| desktop.target(*id).map(|target| (*id, target)))
        .collect()
}

/// the scrolling policy a configuration body declares, past the Lua boundary
fn policy(fields: &str) -> ScrollingConfig {
    let source = format!("sweets.scrolling({{ column_width = 0.5, {fields} }})");
    sweets_config::load_source("scrolling.lua", source.as_bytes())
        .unwrap_or_else(|error| panic!("{source} should load: {error}"))
        .scrolling()
}

fn strip_desktop_with(fields: &str) -> DesktopState {
    let mut desktop = strip_desktop();
    desktop.replace_scrolling(policy(fields));
    desktop
}

#[test]
fn centering_holds_the_focused_column_in_the_middle_of_the_lane() {
    let mut desktop = strip_desktop_with("focus = \"center\"");
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    // half-width columns in a 1000 lane: the focused one sits at 250
    assert!(desktop.focus_and_reveal(second));
    assert_eq!(left_edge(&desktop, second), 250);
    // an end column would need the lane to show what is not there
    assert!(desktop.focus_and_reveal(first));
    assert_eq!(left_edge(&desktop, first), 0);
    assert!(desktop.focus_and_reveal(third));
    assert_eq!(left_edge(&desktop, third), 500);
}

/// the close round is the only animated one, unmap after it must not
/// scroll the strip again
#[test]
fn closing_the_focused_column_scrolls_in_the_close_reflow_not_at_unmap() {
    for direction in ["right", "left"] {
        let mut desktop =
            strip_desktop_with(&format!("focus = \"center\", direction = \"{direction}\""));
        let views = (0..3).map(|_| open(&mut desktop)).collect::<Vec<_>>();
        // the end column that is not the one last opened
        assert!(desktop.focus_and_reveal(views[0]));
        let inserted = open(&mut desktop);

        assert!(desktop.begin_close_reflow(inserted));
        desktop.prepare_close_focus(inserted, None);
        let reflow = geometry(&desktop, &views);
        assert!(desktop.unmap_view(inserted));
        assert_eq!(desktop.focused(), Some(views[0]), "direction {direction}");
        assert_eq!(geometry(&desktop, &views), reflow, "direction {direction}");
    }
}

#[test]
fn center_window_centres_a_column_that_fit_left_at_an_edge() {
    let mut desktop = strip_desktop();
    let _first = open(&mut desktop);
    let second = open(&mut desktop);
    let _third = open(&mut desktop);
    // fit scrolls the middle column just far enough and stops there
    assert!(desktop.focus_and_reveal(second));
    assert_eq!(left_edge(&desktop, second), 0);
    let center = RevealIntent::Center(ColumnCenter::Focused);
    assert!(desktop.reveal_view_with(second, center));
    assert_eq!(left_edge(&desktop, second), 250);
    // centring again asks for the place it already has
    assert!(!desktop.reveal_view_with(second, center));
}

#[test]
fn pointer_entry_scrolls_only_once_enough_of_the_column_is_already_shown() {
    let mut desktop = strip_desktop();
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert!(desktop.focus_and_reveal(second));
    // the view starts at 250, so the first column shows half of its 500
    assert!(desktop.reveal_view_with(second, RevealIntent::Center(ColumnCenter::Focused)));
    assert_eq!(left_edge(&desktop, first), -250);

    // the default never scrolls, however much is shown
    assert!(!desktop.reveal_view_with(first, RevealIntent::PointerEntry));
    assert_eq!(left_edge(&desktop, first), -250);

    desktop.replace_scrolling(policy("follow_min_visible = 0.75"));
    // half is short of three quarters
    assert!(!desktop.reveal_view_with(first, RevealIntent::PointerEntry));
    desktop.replace_scrolling(policy("follow_min_visible = 0.4"));
    assert!(desktop.reveal_view_with(first, RevealIntent::PointerEntry));
    assert_eq!(left_edge(&desktop, first), 0);
    let _ = third;
}

#[test]
fn wrapping_ranks_below_the_adjacent_monitor_and_is_off_by_default() {
    let mut desktop = strip_desktop();
    desktop.replace_focus_direction_only_overlap(true);
    let first = open(&mut desktop);
    let _second = open(&mut desktop);
    let third = open(&mut desktop);
    let views = [first, _second, third];
    assert_eq!(desktop.focused(), Some(third));
    // the strip's end with nothing beyond it and wrapping off
    assert!(!desktop.focus_direction(Direction::Right, &geometry(&desktop, &views), true));
    assert_eq!(desktop.focused(), Some(third));

    desktop.replace_scrolling(policy("wrap_focus = true"));
    assert!(desktop.focus_direction(Direction::Right, &geometry(&desktop, &views), true));
    assert_eq!(desktop.focused(), Some(first));
    assert!(desktop.focus_direction(Direction::Left, &geometry(&desktop, &views), true));
    assert_eq!(desktop.focused(), Some(third));

    // a monitor that way outranks the wrap, so the selection leaves the strip
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", OUTPUT),
        OutputDescriptor::test("right", LayoutRect::new((1000, 0), (1000, 600))),
    ]);
    assert!(desktop.focus_direction(Direction::Right, &geometry(&desktop, &views), true));
    assert_eq!(desktop.focused(), None);
}
