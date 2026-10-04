use super::{open, rect, strip_desktop_with};
use crate::desktop::{ColumnSide, Direction};

#[test]
fn toggle_restores_one_stack_with_its_dormant_members_and_shared_width() {
    let mut desktop = strip_desktop_with("column_width = 0.7");
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert!(desktop.focus_and_reveal(second));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.focus_and_reveal(third));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.set_minimized(second, true));
    assert!(desktop.group_toggle());
    assert_eq!(desktop.group_members(third), [first, second, third]);
    assert_eq!(rect(&desktop, first), rect(&desktop, third));
    assert!(!desktop.is_visible(first));
    assert!(desktop.set_minimized(second, false));
    assert_eq!(rect(&desktop, second), rect(&desktop, third));
    assert!(desktop.group_toggle());
    let stacked = [first, second, third].map(|id| rect(&desktop, id));
    assert!(stacked.iter().all(|rect| rect.size.0 == 1000));
    assert_eq!(stacked.map(|rect| rect.location.1), [0, 200, 400]);
    assert!(desktop.group_members(first).is_empty());
}

#[test]
fn cross_axis_focus_walks_tabs_without_wrapping_in_every_strip_direction() {
    for (direction, before, after) in [
        ("right", Direction::Up, Direction::Down),
        ("left", Direction::Up, Direction::Down),
        ("down", Direction::Left, Direction::Right),
        ("up", Direction::Left, Direction::Right),
    ] {
        let mut desktop =
            strip_desktop_with(&format!("direction = \"{direction}\", wrap_focus = true"));
        let first = open(&mut desktop);
        let second = open(&mut desktop);
        let third = open(&mut desktop);
        assert!(desktop.focus_and_reveal(second));
        assert!(desktop.consume_or_expel(ColumnSide::Left));
        assert!(desktop.focus_and_reveal(third));
        assert!(desktop.consume_or_expel(ColumnSide::Left));
        assert!(desktop.group_toggle());
        assert!(desktop.focus_and_reveal(first));
        assert!(!desktop.focus_direction(before, &[], false));
        assert!(desktop.focus_direction(after, &[], false));
        assert_eq!(desktop.focused(), Some(second));
        assert!(desktop.focus_direction(after, &[], false));
        assert_eq!(desktop.focused(), Some(third));
        assert!(!desktop.focus_direction(after, &[], false));
        assert!(desktop.set_minimized(second, true));
        assert!(desktop.focus_direction(before, &[], false));
        assert_eq!(desktop.focused(), Some(first));
    }
}

#[test]
fn consume_adopts_a_tabbed_columns_width_and_expel_preserves_dormant_siblings() {
    let mut desktop = strip_desktop_with("column_width = 0.7");
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    assert!(desktop.focus_and_reveal(first));
    assert!(desktop.resize_focused(
        crate::desktop::ResizeAxis::Horizontal,
        crate::desktop::ResizeDirection::Grow
    ));
    assert_ne!(rect(&desktop, first).size.0, rect(&desktop, second).size.0);
    assert!(desktop.group_toggle());
    assert!(desktop.focus_and_reveal(second));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert_eq!(desktop.group_members(second), [first, second]);
    assert_eq!(rect(&desktop, first), rect(&desktop, second));
    let third = open(&mut desktop);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert_eq!(desktop.group_members(third), [first, second, third]);
    assert!(desktop.set_minimized(second, true));
    assert!(desktop.focus_and_reveal(first));
    assert!(desktop.consume_or_expel(ColumnSide::Right));
    assert_eq!(desktop.group_members(third), [second, third]);
    assert!(desktop.group_members(first).is_empty());
    assert!(desktop.set_minimized(second, false));
    assert_eq!(rect(&desktop, second), rect(&desktop, third));
    assert_ne!(
        rect(&desktop, first).location.0,
        rect(&desktop, third).location.0
    );
    assert_eq!(rect(&desktop, first).size.0, rect(&desktop, third).size.0);
}

#[test]
fn the_last_tab_can_cross_to_an_adjacent_output() {
    for (direction, across, bounds) in [
        (
            "right",
            Direction::Down,
            crate::layout::LayoutRect::new((0, 600), (1000, 600)),
        ),
        (
            "down",
            Direction::Right,
            crate::layout::LayoutRect::new((1000, 0), (1000, 600)),
        ),
    ] {
        let mut desktop = strip_desktop_with(&format!("direction = \"{direction}\""));
        desktop.sync_outputs(vec![
            crate::desktop::OutputDescriptor::test("test", super::OUTPUT),
            crate::desktop::OutputDescriptor::test("other", bounds),
        ]);
        assert!(desktop.focus_output(across));
        let remote = open(&mut desktop);
        assert!(desktop.focus_output(match across {
            Direction::Down => Direction::Up,
            _ => Direction::Left,
        }));
        let first = open(&mut desktop);
        let second = open(&mut desktop);
        assert!(desktop.consume_or_expel(ColumnSide::Left));
        assert!(desktop.group_toggle());
        assert!(desktop.focus_and_reveal(first));
        assert!(desktop.focus_direction(across, &[], true));
        assert_eq!(desktop.focused(), Some(second));
        assert!(desktop.focus_direction(across, &[], true));
        assert_eq!(desktop.focused(), Some(remote));
    }
}
