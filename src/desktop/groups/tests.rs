use super::*;
use crate::{
    desktop::OutputDescriptor,
    layout::{LayoutKind, LayoutRect},
};

fn desktop(count: usize) -> (DesktopState, Vec<ViewId>, WorkspaceRef) {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 700)),
    )]);
    let views = (0..count)
        .map(|_| {
            let view = desktop.create_view(false).expect("workspace");
            assert!(desktop.map_view(view));
            view
        })
        .collect::<Vec<_>>();
    let workspace = desktop.workspace_for_view(views[0]).expect("workspace");
    let order = desktop
        .workspace(workspace)
        .expect("record")
        .tiled_order
        .clone();
    (desktop, order, workspace)
}

fn group(desktop: &mut DesktopState, members: &[ViewId]) -> GroupId {
    let group = desktop.next_group().expect("identity");
    for member in members {
        desktop
            .views
            .iter_mut()
            .find(|view| view.id == *member)
            .expect("view")
            .group = Some(group);
    }
    let workspace = desktop.workspace_for_view(members[0]).expect("workspace");
    desktop.retile_workspace(workspace);
    group
}

#[test]
fn dormant_foreign_entry_splits_a_reappearing_group_identity() {
    let (mut desktop, views, workspace) = desktop(3);
    let original = group(&mut desktop, &views);
    desktop
        .views
        .iter_mut()
        .find(|view| view.id == views[1])
        .expect("view")
        .group = None;
    assert!(desktop.set_minimized(views[1], true));
    let projection = desktop.tiled_projection(workspace);
    assert_eq!(projection.len(), 2);
    assert_eq!(desktop.view(views[0]).expect("view").group, Some(original));
    assert_ne!(desktop.view(views[2]).expect("view").group, Some(original));
}

#[test]
fn focus_selects_one_member_and_every_layout_fans_out_its_target() {
    let (mut desktop, views, workspace) = desktop(3);
    group(&mut desktop, &views[..2]);
    for layout in LayoutKind::ALL {
        desktop.set_layout(layout);
        desktop.focus(views[0]);
        assert_eq!(desktop.tiled_projection(workspace).len(), 2, "{layout:?}");
        assert_eq!(
            desktop.target(views[0]),
            desktop.target(views[1]),
            "{layout:?}"
        );
        assert!(!desktop.is_visible(views[1]), "{layout:?}");
        assert!(
            !desktop.stacking_top_to_bottom().any(|id| id == views[1]),
            "{layout:?}"
        );
        assert!(desktop.is_occluded_by_layout(views[1]), "{layout:?}");
        desktop.focus(views[1]);
        assert!(desktop.is_visible(views[1]), "{layout:?}");
        assert!(!desktop.is_visible(views[0]), "{layout:?}");
    }
}

#[test]
fn floating_returns_to_the_surviving_group_but_never_a_retired_one() {
    let (mut desktop, views, workspace) = desktop(2);
    let original = group(&mut desktop, &views);
    desktop.focus(views[0]);
    assert!(desktop.set_view_floating(views[0], true, (300, 200)));
    assert_eq!(desktop.view(views[0]).expect("view").group, None);
    assert!(desktop.set_view_floating(views[0], false, (300, 200)));
    assert_eq!(desktop.view(views[0]).expect("view").group, Some(original));
    assert_eq!(desktop.tiled_projection(workspace).len(), 1);
    assert!(desktop.set_view_floating(views[0], true, (300, 200)));
    desktop.focus(views[1]);
    assert!(desktop.group_toggle());
    assert!(desktop.set_view_floating(views[0], false, (300, 200)));
    assert_eq!(desktop.view(views[0]).expect("view").group, None);
    assert_eq!(desktop.tiled_projection(workspace).len(), 2);
}

#[test]
fn dormant_end_members_survive_tab_moves_tile_moves_rotations_and_layouts() {
    for dormant in [0, 2] {
        let (mut desktop, views, workspace) = desktop(4);
        let original = group(&mut desktop, &views[..3]);
        assert!(desktop.set_minimized(views[dormant], true));
        desktop.focus(views[1]);
        assert!(desktop.tab_move(CycleDirection::Next));
        assert!(desktop.move_cycled_tile(CycleDirection::Next));
        desktop.rotate_stack(CycleDirection::Next);
        for layout in LayoutKind::ALL {
            desktop.set_layout(layout);
        }
        assert!(desktop.set_minimized(views[dormant], false));
        let projection = desktop.tiled_projection(workspace);
        let slot = projection
            .slots
            .iter()
            .find(|slot| slot.group == Some(original))
            .expect("group run");
        assert_eq!(slot.members.len(), 3, "dormant end {dormant}");
    }
}

#[test]
fn minimize_and_close_show_a_survivor_and_remap_drops_membership() {
    let (mut desktop, views, workspace) = desktop(2);
    group(&mut desktop, &views);
    desktop.focus(views[0]);
    assert!(desktop.set_minimized(views[0], true));
    assert_eq!(desktop.group_shown(views[1]), Some(views[1]));
    assert!(desktop.set_minimized(views[0], false));
    desktop.focus(views[0]);
    assert!(desktop.begin_close_reflow(views[0]));
    assert_eq!(desktop.tiled_projection(workspace).len(), 1);
    assert_eq!(desktop.group_shown(views[1]), Some(views[1]));
    assert!(desktop.unmap_view(views[0]));
    assert!(desktop.map_view(views[0]));
    assert_eq!(desktop.view(views[0]).expect("view").group, None);
}

#[test]
fn lifting_the_shown_tab_detaches_it_and_reveals_the_survivor() {
    let (mut desktop, views, workspace) = desktop(2);
    group(&mut desktop, &views);
    desktop.focus(views[0]);
    desktop
        .begin_tiled_move(views[0], super::super::TiledMoveAnchor::Preserve)
        .expect("lifted tile");
    assert_eq!(desktop.view(views[0]).expect("view").group, None);
    assert_eq!(
        desktop
            .tiled_projection(workspace)
            .views()
            .collect::<Vec<_>>(),
        vec![views[1]]
    );
    assert!(desktop.is_visible(views[1]));
}

#[test]
fn a_group_is_one_strip_column_and_consume_cannot_mix_its_members() {
    let (mut desktop, views, workspace) = desktop(3);
    desktop.set_layout(LayoutKind::Scrolling);
    group(&mut desktop, &views[..2]);
    desktop.focus(views[1]);
    let runs = desktop.column_runs(workspace);
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run.members.len() == 1));
    assert!(!desktop.consume_or_expel(super::super::ColumnSide::Right));
    desktop.focus(views[2]);
    assert!(!desktop.consume_or_expel(super::super::ColumnSide::Left));
}

#[test]
fn closing_the_middle_tab_keeps_both_survivors_in_one_run() {
    let (mut desktop, views, workspace) = desktop(3);
    let original = group(&mut desktop, &views);
    desktop.focus(views[1]);
    assert!(desktop.begin_close_reflow(views[1]));
    let projection = desktop.tiled_projection(workspace);
    assert_eq!(projection.len(), 1);
    assert_eq!(projection.slots[0].group, Some(original));
    assert_eq!(projection.slots[0].members, [views[0], views[2]]);
}

#[test]
fn bar_reservation_preserves_content_and_stays_inside_a_tiny_slot() {
    let (mut desktop, views, workspace) = desktop(2);
    group(&mut desktop, &views);
    let projection = desktop.tiled_projection(workspace);
    for (height, expected) in [(1, (0, 0)), (10, (9, 0)), (26, (24, 1)), (700, (24, 4))] {
        let slot = LayoutRect::new((12, 15), (500, height));
        let assignments = projection.assignments(vec![slot], &desktop.tabs);
        assert_eq!(assignments.len(), 2);
        for assignment in assignments {
            assert_eq!(assignment.tab_reservation, expected);
            assert!(assignment.target.size.1 >= 1);
            assert_eq!(
                assignment.target.location.1 + assignment.target.size.1,
                15 + height
            );
        }
    }
}

#[test]
fn smart_decoration_counts_the_group_slot_and_singleton_hiding_releases_space() {
    let (mut desktop, views, workspace) = desktop(2);
    desktop.update_layout_config(
        None,
        None,
        None,
        Some(crate::layout::LayoutGaps::uniform(8, 8, true)),
        Some(crate::layout::LayoutBorder {
            width: 4,
            smart: true,
        }),
        None,
    );
    group(&mut desktop, &views);
    for view in &views {
        assert_eq!(desktop.border_width(*view), 0);
        assert!(
            desktop
                .smart_gaps_suppress_corner_radius(*view, desktop.target(*view).expect("target"))
        );
    }
    let config = sweets_config::load_source(
        std::path::PathBuf::from("tabs-test.lua"),
        b"sweets.tabs({hide_when_single=true})",
    )
    .expect("valid config");
    desktop.replace_tabs(config.tabs());
    desktop.set_minimized(views[0], true);
    assert_eq!(desktop.tiled_projection(workspace).len(), 1);
    assert!(desktop.tab_bar(views[1]).is_none());
    assert_eq!(
        desktop.target(views[1]),
        desktop.workspace(workspace).expect("record").last_bounds
    );
    desktop.set_minimized(views[0], false);
    assert!(
        desktop
            .tab_bar(desktop.group_shown(views[1]).expect("shown"))
            .is_some()
    );
}

#[test]
fn resizing_a_later_tab_retains_the_group_weight_after_switching() {
    let (mut desktop, views, _) = desktop(3);
    desktop.set_layout(LayoutKind::Columns);
    group(&mut desktop, &views[..2]);
    desktop.focus(views[1]);
    let before = desktop.target(views[1]).expect("target");
    assert!(desktop.resize_focused(
        super::super::ResizeAxis::Horizontal,
        super::super::ResizeDirection::Grow
    ));
    let resized = desktop.target(views[1]).expect("target");
    assert_ne!(before.size.0, resized.size.0);
    desktop.focus(views[0]);
    assert_eq!(desktop.target(views[0]), Some(resized));
}

#[test]
fn exhausted_group_ids_never_wrap_or_change_membership() {
    let (mut desktop, views, _) = desktop(1);
    desktop.next_group_id = u64::MAX;
    assert!(!desktop.group_toggle());
    assert!(desktop.view(views[0]).expect("view").group.is_none());
}

#[test]
fn the_presented_bar_retains_dormant_members_for_capture_privacy() {
    let (mut desktop, views, _) = desktop(3);
    group(&mut desktop, &views);
    desktop.set_minimized(views[0], true);
    desktop.focus(views[1]);
    let bar = desktop.tab_bar(views[1]).expect("shown group");
    assert_eq!(bar.all_members, views);
    assert!(!bar.members.contains(&views[0]));
}
