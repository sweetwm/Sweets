use super::{open, policy, rect, strip_desktop_with};
use crate::desktop::{
    ColumnSide, CycleDirection, Direction, LayoutResetScope, ResizeAxis, ResizeDirection,
    ResizeEdge, scrolling::StripEntry,
};
use crate::layout::LayoutRect;

#[test]
fn cycling_turns_one_strip_until_a_reset_restores_the_configured_direction() {
    let mut desktop = strip_desktop_with("");
    let first = open(&mut desktop);
    open(&mut desktop);
    let third = open(&mut desktop);
    assert_eq!(rect(&desktop, third), LayoutRect::new((500, 0), (500, 600)));

    // clockwise from right is down, and the focused end column stays shown
    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert_eq!(
        rect(&desktop, third),
        LayoutRect::new((0, 300), (1000, 300))
    );
    assert!(!desktop.is_visible(first));

    // a reload changing the default leaves the cycled workspace alone
    desktop.replace_scrolling(policy("direction = \"left\""));
    assert_eq!(
        rect(&desktop, third),
        LayoutRect::new((0, 300), (1000, 300))
    );

    // counterclockwise twice from down: right, then up
    assert!(desktop.cycle_master_position(CycleDirection::Previous));
    assert_eq!(rect(&desktop, third), LayoutRect::new((500, 0), (500, 600)));
    assert!(desktop.cycle_master_position(CycleDirection::Previous));
    assert_eq!(rect(&desktop, third), LayoutRect::new((0, 0), (1000, 300)));

    // reset follows the reloaded default rather than the old one
    assert!(desktop.reset_layout(LayoutResetScope::Current));
    assert_eq!(rect(&desktop, third), LayoutRect::new((0, 0), (500, 600)));
    assert!(desktop.is_visible(third));
}

#[test]
fn a_down_strip_steps_columns_vertically_and_members_sideways() {
    let mut desktop = strip_desktop_with("direction = \"down\"");
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    // columns are half the lane's height and the view follows to the end
    assert_eq!(
        rect(&desktop, third),
        LayoutRect::new((0, 300), (1000, 300))
    );
    assert_eq!(rect(&desktop, second), LayoutRect::new((0, 0), (1000, 300)));

    assert!(desktop.focus_direction(Direction::Up, &[], false));
    assert_eq!(desktop.focused(), Some(second));
    // no column past the end and no monitor below
    assert!(desktop.focus_direction(Direction::Down, &[], false));
    assert!(!desktop.focus_direction(Direction::Down, &[], false));

    assert!(desktop.focus_and_reveal(second));
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    // members of one column share its height side by side
    assert_eq!(rect(&desktop, first).size, (500, 300));
    assert_eq!(rect(&desktop, second).location.0, 500);
    assert!(desktop.focus_direction(Direction::Left, &[], false));
    assert_eq!(desktop.focused(), Some(first));
    assert!(desktop.move_focused(Direction::Right, &[], false));
    assert_eq!(rect(&desktop, first).location.0, 500);

    // physical axes: across the strip trades members, along it sizes the column
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert!(rect(&desktop, first).size.0 > 500);
    assert_eq!(rect(&desktop, first).size.1, 300);
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(rect(&desktop, first).size.1, 360);

    // a reload to another direction lays the same columns out on the other axis
    assert!(desktop.replace_scrolling(policy("")));
    assert_eq!(rect(&desktop, third).size, (500, 600));
    assert!(desktop.is_visible(first));
}

#[test]
fn a_left_strip_puts_its_trailing_edge_and_drop_bands_on_the_screen_left() {
    let mut desktop = strip_desktop_with("direction = \"left\"");
    let first = open(&mut desktop);
    let second = open(&mut desktop);
    let third = open(&mut desktop);
    assert_eq!(rect(&desktop, third), LayoutRect::new((0, 0), (500, 600)));
    assert_eq!(
        rect(&desktop, second),
        LayoutRect::new((500, 0), (500, 600))
    );
    assert!(!desktop.is_visible(first));

    // Left heads for the strip's end, so from the end it has nowhere to go
    assert!(!desktop.focus_direction(Direction::Left, &[], false));
    assert!(desktop.focus_direction(Direction::Right, &[], false));
    assert_eq!(desktop.focused(), Some(second));

    let workspace = desktop
        .workspace_for_view(third)
        .unwrap_or_else(|| panic!("a mapped view has a workspace"));
    let entry = |desktop: &mut crate::desktop::DesktopState, x: f64| {
        desktop.strip_drop_entry(workspace, (x, 300.0))
    };
    // screen right of the end column is its leading edge, screen left its trailing
    assert_eq!(entry(&mut desktop, 450.0), Some(StripEntry::Column(2)));
    assert_eq!(entry(&mut desktop, 50.0), Some(StripEntry::Column(3)));
    assert!(matches!(
        entry(&mut desktop, 250.0),
        Some(StripEntry::Join { index: 3, .. })
    ));

    assert!(desktop.focus_and_reveal(third));
    let grab = desktop
        .begin_tiled_resize(third, ResizeEdge::new(true, false, false, false))
        .unwrap_or_else(|| panic!("the screen left edge of a left strip drags"));
    assert_eq!(grab.edges(), ResizeEdge::new(true, false, false, false));
    // dragging the trailing edge outward grows the column and keeps its leading edge
    assert!(desktop.update_tiled_resize(&grab, (-100, 0)));
    let grown = rect(&desktop, third);
    assert_eq!(grown.size.0, 600);
    assert_eq!(grown.location.0 + grown.size.0, 500);
}
