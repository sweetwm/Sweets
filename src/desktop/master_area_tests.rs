use sweets_config::MasterCountChange;

use super::{
    DesktopState, LayoutResetScope, OutputDescriptor, ResizeAxis, ResizeDirection, ViewId,
};
use crate::layout::{LayoutKind, LayoutRect, MasterCount};

/// a 1000x600 tile workspace; every map enters as master, so the order is reversed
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

fn target(desktop: &DesktopState, id: ViewId) -> Option<LayoutRect> {
    desktop.target(id)
}

#[test]
fn centered_single_stack_reload_and_window_close_keep_the_master_slot() {
    let (mut desktop, views) = desktop_with_views(3);
    assert!(desktop.set_layout(LayoutKind::Centered));
    let [low_stack, high_stack, master] = views.as_slice() else {
        panic!("three mapped views");
    };
    let centered_master = target(&desktop, *master);
    let centered_stack = target(&desktop, *high_stack);
    assert!(desktop.replace_center_when_single_stack(true));
    assert!(!desktop.replace_center_when_single_stack(true));
    assert!(desktop.unmap_view(*low_stack));
    assert_eq!(target(&desktop, *master), centered_master);
    assert_eq!(target(&desktop, *high_stack), centered_stack);
    assert!(desktop.replace_center_when_single_stack(false));
    assert_ne!(target(&desktop, *master), centered_master);
    assert!(desktop.replace_center_when_single_stack(true));
    assert_eq!(target(&desktop, *master), centered_master);
}

#[test]
fn centered_single_stack_prospective_slot_matches_the_mapped_target() {
    let (mut desktop, _) = desktop_with_views(1);
    assert!(desktop.set_layout(LayoutKind::Centered));
    assert!(desktop.replace_center_when_single_stack(true));
    desktop.replace_new_window(sweets_config::NewWindowPlacement::Stack);
    for index in 1..=2 {
        let entering = desktop.create_view(false).expect("available view id");
        let workspace = desktop.view(entering).expect("new view").workspace;
        let preview = desktop.prospective_slot(workspace, entering, index, None);
        assert_eq!(preview, desktop.initial_tiled_target(entering));
        assert!(desktop.map_view(entering));
        assert_eq!(desktop.target(entering), preview);
    }
}

#[test]
fn stack_top_previews_the_first_stack_slot_after_the_visible_masters() {
    let (mut desktop, views) = desktop_with_views(5);
    let [_, first_stack, second_master, minimized, first_master] = views.as_slice() else {
        panic!("five mapped views");
    };
    assert!(desktop.update_default_master_count(MasterCount::new(2)));
    assert!(desktop.set_minimized(*minimized, true));
    let master_targets = [
        target(&desktop, *first_master),
        target(&desktop, *second_master),
    ];
    desktop.replace_new_window(sweets_config::NewWindowPlacement::StackTop);

    let entering = desktop.create_view(false).expect("available view id");
    let preview = desktop.initial_tiled_target(entering);
    assert_eq!(preview, Some(LayoutRect::new((500, 0), (500, 200))));
    assert!(desktop.map_view(entering));
    assert_eq!(target(&desktop, entering), preview);
    assert_eq!(
        target(&desktop, *first_stack),
        Some(LayoutRect::new((500, 200), (500, 200)))
    );
    assert_eq!(
        [
            target(&desktop, *first_master),
            target(&desktop, *second_master)
        ],
        master_targets
    );
}

#[test]
fn every_accepted_press_changes_the_drawn_master_area() {
    let (mut desktop, views) = desktop_with_views(3);
    let [stack_low, stack_high, master] = views.as_slice() else {
        return;
    };

    assert!(!desktop.change_master_count(MasterCountChange::Remove));
    assert!(desktop.change_master_count(MasterCountChange::Add));
    assert_eq!(
        target(&desktop, *master),
        Some(LayoutRect::new((0, 0), (500, 300)))
    );
    assert_eq!(
        target(&desktop, *stack_high),
        Some(LayoutRect::new((0, 300), (500, 300)))
    );
    assert_eq!(
        target(&desktop, *stack_low),
        Some(LayoutRect::new((500, 0), (500, 600)))
    );

    // all three are masters now, and a fourth has nothing to hold
    assert!(desktop.change_master_count(MasterCountChange::Add));
    assert!(!desktop.change_master_count(MasterCountChange::Add));
    assert_eq!(
        target(&desktop, *stack_low),
        Some(LayoutRect::new((0, 400), (1000, 200)))
    );

    // a closed window leaves a stored count the layout clamps; removing
    // starts from what is drawn, so the press is never invisible
    assert!(desktop.unmap_view(*stack_low));
    assert!(desktop.change_master_count(MasterCountChange::Remove));
    assert_eq!(
        target(&desktop, *master),
        Some(LayoutRect::new((0, 0), (500, 600)))
    );

    assert!(desktop.set_layout(LayoutKind::Grid));
    assert!(!desktop.change_master_count(MasterCountChange::Add));
}

#[test]
fn reload_keeps_a_changed_count_and_reset_restores_the_configured_one() {
    let (mut desktop, views) = desktop_with_views(4);
    let master = views[3];

    assert!(desktop.update_default_master_count(MasterCount::new(2)));
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((500, 300))
    );

    assert!(desktop.change_master_count(MasterCountChange::Add));
    // other workspaces follow the reload; this one keeps its own count
    desktop.update_default_master_count(MasterCount::ONE);
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((500, 200))
    );

    assert!(desktop.reset_layout(LayoutResetScope::Current));
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((500, 600))
    );
    assert!(!desktop.reset_layout(LayoutResetScope::Current));
}

#[test]
fn swapping_trades_with_the_most_recent_master_and_back() {
    let (mut desktop, views) = desktop_with_views(4);
    let [stack_low, stack_high, second_master, first_master] = views.as_slice() else {
        return;
    };
    assert!(desktop.change_master_count(MasterCountChange::Add));
    let first_slot = target(&desktop, *first_master);
    let second_slot = target(&desktop, *second_master);

    // the last map already holds focus
    assert!(desktop.focus(*second_master));
    assert!(desktop.focus(*stack_low));
    assert!(desktop.swap_with_master());
    assert_eq!(target(&desktop, *stack_low), second_slot);
    assert_eq!(desktop.focused(), Some(*stack_low));

    // a master trades back with the stack member focused before it
    assert!(desktop.swap_with_master());
    assert_eq!(target(&desktop, *second_master), second_slot);
    assert!(target(&desktop, *stack_high).is_some());
    // the master nobody focused never moved
    assert_eq!(target(&desktop, *first_master), first_slot);
}

#[test]
fn an_unshifted_resize_follows_the_only_axis_a_tile_workspace_has() {
    // three windows, one master: two axes, so the unshifted action is horizontal
    let (mut desktop, views) = desktop_with_views(3);
    let master = views[2];
    assert_eq!(desktop.focused(), Some(master));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((550, 600))
    );
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    // two masters and a stack still have both axes
    assert!(desktop.change_master_count(MasterCountChange::Add));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((550, 300))
    );
    assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert_eq!(
        target(&desktop, master).map(|rect| rect.size),
        Some((550, 330))
    );
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Shrink));

    // every window a master: the only boundaries run along the stack axis,
    // so the unshifted action follows them rather than doing nothing
    assert!(desktop.change_master_count(MasterCountChange::Add));
    assert_eq!(target(&desktop, master).map(|rect| rect.size.0), Some(1000));
    let before = target(&desktop, master).map(|rect| rect.size.1);
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    let after = target(&desktop, master).map(|rect| rect.size.1);
    assert!(after > before, "{before:?} -> {after:?}");
}

#[test]
fn deck_draws_every_master_and_resizes_only_its_divider() {
    let (mut desktop, views) = desktop_with_views(4);
    let [stack_low, stack_high, second_master, first_master] = views.as_slice() else {
        return;
    };
    assert!(desktop.set_layout(LayoutKind::Deck));
    assert!(desktop.change_master_count(MasterCountChange::Add));
    assert!(desktop.is_visible(*first_master));
    assert!(desktop.is_visible(*second_master));
    assert_eq!(
        [*stack_high, *stack_low]
            .iter()
            .filter(|id| desktop.is_visible(**id))
            .count(),
        1
    );

    assert_eq!(desktop.focused(), Some(*first_master));
    assert!(!desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
    assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
    assert_eq!(
        target(&desktop, *first_master).map(|rect| rect.size),
        Some((550, 300))
    );
}
