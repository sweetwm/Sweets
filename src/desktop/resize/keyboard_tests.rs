use super::{ResizeAxis, ResizeDirection};
use crate::{
    desktop::{CycleDirection, DesktopState, OutputDescriptor, ViewId},
    layout::LayoutRect,
};

#[test]
fn tile_keyboard_resize_follows_physical_axes_and_master_rotation() {
    let (mut desktop, views) = desktop_with_views(3);
    let [bottom, top, master] = views.as_slice() else {
        return;
    };

    assert!(desktop.focus(*top));
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((500, 600)));
    assert_eq!(target_size(&desktop, *top), Some((500, 330)));
    assert_eq!(target_size(&desktop, *bottom), Some((500, 270)));

    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Shrink));
    assert_eq!(target_size(&desktop, *top), Some((500, 300)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((450, 600)));
    assert_eq!(target_size(&desktop, *top), Some((550, 300)));

    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((1000, 240)));
    assert_eq!(target_size(&desktop, *top), Some((500, 360)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *top), Some((550, 360)));
    assert_eq!(target_size(&desktop, *bottom), Some((450, 360)));
    for _ in 0..8 {
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    }
    assert!(!desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *top), Some((950, 360)));
    assert_eq!(target_size(&desktop, *bottom), Some((50, 360)));
}

#[test]
fn two_tile_horizontal_action_follows_the_sole_split_through_rotation() {
    let (mut desktop, views) = desktop_with_views(2);
    let [stack, master] = views.as_slice() else {
        return;
    };

    assert!(desktop.focus(*stack));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((450, 600)));
    assert_eq!(target_size(&desktop, *stack), Some((550, 600)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((1000, 270)));
    assert_eq!(target_size(&desktop, *stack), Some((1000, 330)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    assert!(desktop.focus(*master));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((1000, 330)));
    assert_eq!(target_size(&desktop, *stack), Some((1000, 270)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    assert!(desktop.focus(*stack));
    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((450, 600)));
    assert_eq!(target_size(&desktop, *stack), Some((550, 600)));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((1000, 270)));
    assert_eq!(target_size(&desktop, *stack), Some((1000, 330)));
}

#[test]
fn centered_keyboard_resize_isolates_the_focused_side_stack() {
    let (mut desktop, views) = desktop_with_views(5);
    assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));
    let [low_bottom, high_bottom, low_top, high_top, master] = views.as_slice() else {
        return;
    };

    assert!(desktop.focus(*high_top));
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *master), Some((500, 600)));
    assert_eq!(target_size(&desktop, *high_top), Some((250, 330)));
    assert_eq!(target_size(&desktop, *high_bottom), Some((250, 270)));
    assert_eq!(target_size(&desktop, *low_top), Some((250, 300)));
    assert_eq!(target_size(&desktop, *low_bottom), Some((250, 300)));
}

#[test]
fn centered_single_stack_keyboard_resize_keeps_the_master_centered() {
    let (mut desktop, views) = desktop_with_views(2);
    assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));
    assert!(desktop.replace_center_when_single_stack(true));
    let master = views[1];
    let stack = views[0];
    assert_eq!(desktop.focused(), Some(master));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(
        desktop.target(master),
        Some(LayoutRect::new((225, 0), (550, 600)))
    );
    assert_eq!(
        desktop.target(stack),
        Some(LayoutRect::new((775, 0), (225, 600)))
    );
}

#[test]
fn grid_keyboard_resize_keeps_column_and_row_state_independent() {
    let (mut desktop, views) = desktop_with_views(4);
    assert!(desktop.set_layout(sweets_config::LayoutKind::Grid));
    let [bottom_right, bottom_left, top_right, top_left] = views.as_slice() else {
        return;
    };

    assert_eq!(desktop.focused(), Some(*top_left));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *top_left), Some((550, 300)));
    assert_eq!(target_size(&desktop, *top_right), Some((450, 300)));
    assert_eq!(target_size(&desktop, *bottom_left), Some((500, 300)));
    assert_eq!(target_size(&desktop, *bottom_right), Some((500, 300)));

    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(target_size(&desktop, *top_left), Some((550, 330)));
    assert_eq!(target_size(&desktop, *top_right), Some((450, 330)));
    assert_eq!(target_size(&desktop, *bottom_left), Some((500, 270)));
    assert_eq!(target_size(&desktop, *bottom_right), Some((500, 270)));
}

#[test]
fn one_axis_and_shared_slot_layouts_reject_unowned_boundaries() {
    let (mut desktop, views) = desktop_with_views(3);
    let Some(focused) = views.last().copied() else {
        return;
    };
    assert_eq!(desktop.focused(), Some(focused));

    assert!(desktop.set_layout(sweets_config::LayoutKind::Columns));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));

    assert!(desktop.set_layout(sweets_config::LayoutKind::Deck));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));

    assert!(desktop.set_layout(sweets_config::LayoutKind::Monocle));
    assert!(!desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
}

#[test]
fn columns_unshifted_resize_follows_its_running_axis_through_rotation() {
    let (mut desktop, views) = desktop_with_views(3);
    let Some(focused) = views.last().copied() else {
        return;
    };
    assert!(desktop.set_layout(sweets_config::LayoutKind::Columns));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));

    for running_axis in [
        ResizeAxis::Horizontal,
        ResizeAxis::Vertical,
        ResizeAxis::Horizontal,
        ResizeAxis::Vertical,
    ] {
        let before = target_size(&desktop, focused).unwrap_or((0, 0));
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        let after = target_size(&desktop, focused).unwrap_or((0, 0));
        assert_axis_grew(before, after, running_axis);
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
        assert_eq!(target_size(&desktop, focused), Some(before));

        if running_axis == ResizeAxis::Vertical {
            assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
            let after = target_size(&desktop, focused).unwrap_or((0, 0));
            assert_axis_grew(before, after, ResizeAxis::Vertical);
            assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Shrink));
            assert_eq!(target_size(&desktop, focused), Some(before));
        }

        assert!(desktop.cycle_master_position(CycleDirection::Next));
    }
}

#[test]
fn deck_unshifted_resize_follows_its_only_boundary_through_rotation() {
    let (mut desktop, views) = desktop_with_views(3);
    let Some(master) = views.last().copied() else {
        return;
    };
    let Some(stack) = views.first().copied() else {
        return;
    };
    assert!(desktop.set_layout(sweets_config::LayoutKind::Deck));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));

    for split_axis in [
        ResizeAxis::Horizontal,
        ResizeAxis::Vertical,
        ResizeAxis::Horizontal,
        ResizeAxis::Vertical,
    ] {
        let before = target_size(&desktop, master).unwrap_or((0, 0));
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        let after = target_size(&desktop, master).unwrap_or((0, 0));
        assert_axis_grew(before, after, split_axis);
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
        assert_eq!(target_size(&desktop, master), Some(before));
        assert!(desktop.cycle_master_position(CycleDirection::Next));
    }

    assert!(desktop.cycle_master_position(CycleDirection::Next));
    assert!(desktop.focus(stack));
    let before = target_size(&desktop, stack).unwrap_or((0, 0));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    let after = target_size(&desktop, stack).unwrap_or((0, 0));
    assert_axis_grew(before, after, ResizeAxis::Vertical);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));
    assert_eq!(target_size(&desktop, stack), Some(before));
}

fn desktop_with_views(count: usize) -> (DesktopState, Vec<ViewId>) {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 600)),
    )]);
    let views = (0..count)
        .map(|_| desktop.create_view(false).unwrap_or(ViewId(0)))
        .collect::<Vec<_>>();
    for view in &views {
        assert!(desktop.map_view(*view));
    }
    (desktop, views)
}

fn target_size(desktop: &DesktopState, view: ViewId) -> Option<(i32, i32)> {
    desktop.target(view).map(|target| target.size)
}

fn assert_axis_grew(before: (i32, i32), after: (i32, i32), axis: ResizeAxis) {
    match axis {
        ResizeAxis::Horizontal => {
            assert!(after.0 > before.0);
            assert_eq!(after.1, before.1);
        }
        ResizeAxis::Vertical => {
            assert_eq!(after.0, before.0);
            assert!(after.1 > before.1);
        }
    }
}
