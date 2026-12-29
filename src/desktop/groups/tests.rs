use super::*;
use crate::{
    desktop::{OutputDescriptor, XdgMembership},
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
fn group_queries_keep_runs_separate_and_ignore_dormant_representatives() {
    let (mut desktop, views, workspace) = desktop(6);
    group(&mut desktop, &views[..3]);
    group(&mut desktop, &views[4..]);
    desktop.focus(views[1]);
    desktop.focus(views[5]);
    for member in &views[..3] {
        assert_eq!(desktop.group_shown(*member), Some(views[1]));
    }
    assert_eq!(desktop.group_shown(views[3]), None);
    assert_eq!(desktop.group_shown(views[4]), Some(views[5]));
    assert!(desktop.set_minimized(views[1], true));
    assert_eq!(desktop.group_shown(views[1]), None);
    for member in [views[0], views[2]] {
        assert_eq!(
            desktop.group_shown(member),
            desktop
                .tiled_projection(workspace)
                .slots
                .iter()
                .find(|slot| slot.members.contains(&member))
                .map(|slot| slot.view)
        );
    }
    // no retained focus or recency: the last eligible raw member wins the tie
    desktop.workspace_mut(workspace).expect("workspace").focused = None;
    for view in &mut desktop.views {
        view.focus_mark = None;
    }
    assert_eq!(desktop.group_shown(views[0]), Some(views[2]));
    assert_eq!(desktop.group_shown(views[4]), Some(views[5]));
}

#[test]
fn logical_membership_preserves_raw_positions_and_has_no_shown_dormant_member() {
    let (mut desktop, views, _) = desktop(4);
    let identity = group(&mut desktop, &views[..3]);
    desktop.focus(views[1]);
    for (index, id) in views[..3].iter().enumerate() {
        assert_eq!(
            desktop.group_membership(*id),
            Some(GroupMembership {
                locked: false,
                id: identity,
                index,
                shown: index == 1,
            })
        );
    }
    assert_eq!(desktop.group_membership(views[3]), None);
    assert!(desktop.set_minimized(views[0], true));
    assert_eq!(desktop.group_membership(views[1]).expect("member").index, 1);
    assert!(desktop.group_membership(views[1]).expect("member").shown);
    assert!(desktop.set_minimized(views[1], true));
    assert!(desktop.group_membership(views[2]).expect("member").shown);
    assert!(desktop.set_minimized(views[2], true));
    let all = desktop.group_memberships();
    for (index, id) in views[..3].iter().enumerate() {
        let expected = GroupMembership {
            locked: false,
            id: identity,
            index,
            shown: false,
        };
        assert_eq!(all.get(id), Some(&expected));
        assert_eq!(desktop.group_membership(*id), Some(expected));
    }
    assert!(desktop.set_minimized(views[0], false));
    assert!(desktop.group_membership(views[0]).expect("member").shown);
    desktop.focus(views[0]);
    assert!(desktop.group_toggle());
    assert!(desktop.group_memberships().is_empty());
    assert!(
        views
            .iter()
            .all(|id| desktop.group_membership(*id).is_none())
    );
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
fn tab_bar_choice_reclaims_space_and_reset_uses_reloaded_singleton_policy() {
    use sweets_config::TabBarAction::{Hide, Reset, Show, Toggle};
    let (mut desktop, views, _) = desktop(4);
    let original = group(&mut desktop, &views[..2]);
    group(&mut desktop, &views[2..]);
    desktop.focus(views[0]);
    let shown = desktop.target(views[0]).expect("shown target");
    let neighbor = desktop.target(views[2]);
    assert!(desktop.set_group_tab_bar(Hide));
    let hidden = desktop.target(views[0]).expect("hidden target");
    assert_eq!(hidden.location.1 + 28, shown.location.1);
    assert_eq!(hidden.size.1, shown.size.1 + 28);
    assert_eq!(desktop.target(views[1]), Some(hidden));
    assert_eq!(desktop.target(views[2]), neighbor);
    assert!(desktop.tab_bar(views[0]).is_none());
    let next = desktop
        .tab_target(TabSelection::Cycle(CycleDirection::Next))
        .expect("next tab");
    assert_eq!(next, views[1]);
    desktop.focus(next);
    assert_eq!(desktop.group_members(next), views[..2]);
    let config =
        sweets_config::load_source("tabs.lua", b"sweets.tabs({hide_when_single=true, gap=8})")
            .expect("valid config");
    assert!(desktop.replace_tabs(config.tabs()));
    assert!(desktop.tab_bar(next).is_none());
    assert!(desktop.set_minimized(views[0], true));
    assert!(desktop.set_group_tab_bar(Show));
    assert!(desktop.tab_bar(next).is_some());
    assert!(desktop.set_group_tab_bar(Reset));
    assert!(desktop.tab_bar(next).is_none());
    assert!(desktop.set_group_tab_bar(Toggle));
    assert!(desktop.tab_bar(next).is_some());
    assert!(desktop.set_minimized(views[0], false));
    assert_eq!(
        desktop.group_membership(next).expect("membership").id,
        original
    );
    assert!(desktop.set_group_tab_bar(Toggle));
    assert!(desktop.tab_bar(next).is_none());
}

#[test]
fn tab_bar_choice_follows_split_move_join_and_group_retirement() {
    use sweets_config::TabBarAction::Hide;
    let (mut desktop, views, workspace) = desktop(4);
    desktop.set_layout(LayoutKind::Columns);
    let original = group(&mut desktop, &views[..3]);
    desktop.focus(views[0]);
    assert!(desktop.set_group_tab_bar(Hide));
    desktop
        .views
        .iter_mut()
        .find(|view| view.id == views[1])
        .expect("view")
        .group = None;
    desktop.retile_workspace(workspace);
    let split = desktop.group_membership(views[2]).expect("split").id;
    assert_ne!(split, original);
    assert!(desktop.tab_bar(views[2]).is_none());
    assert!(!desktop.group_tab_bar_visible(split, 1));
    assert!(desktop.move_focused_to_workspace(
        super::super::WorkspaceId::from_number(2).expect("workspace"),
        false,
    ));
    assert_eq!(
        desktop.group_membership(views[0]).expect("moved").id,
        original
    );
    assert!(!desktop.group_tab_bar_visible(original, 1));
    desktop.focus(views[2]);
    assert!(desktop.group_join(Direction::Right));
    let destination = desktop.group_membership(views[2]).expect("joined").id;
    assert_ne!(destination, split);
    assert!(desktop.group_tab_bar_visible(destination, 2));
    assert!(!desktop.group_tab_bars.contains_key(&split));
    assert!(desktop.unmap_view(views[0]));
    assert!(desktop.group_tab_bars.is_empty());
    desktop.focus(views[2]);
    assert!(desktop.set_group_tab_bar(Hide));
    assert!(desktop.group_toggle());
    assert!(desktop.group_tab_bars.is_empty());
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
fn a_group_is_one_strip_column_and_expel_detaches_only_the_focused_tab() {
    let (mut desktop, views, workspace) = desktop(3);
    desktop.set_layout(LayoutKind::Scrolling);
    group(&mut desktop, &views[..2]);
    desktop.focus(views[1]);
    let runs = desktop.column_runs(workspace);
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run.members.len() == 1));
    assert!(desktop.consume_or_expel(super::super::ColumnSide::Right));
    assert!(desktop.group_members(views[1]).is_empty());
    assert_eq!(desktop.group_members(views[0]), [views[0]]);
    assert_eq!(desktop.column_runs(workspace).len(), 3);
    assert!(desktop.consume_or_expel(super::super::ColumnSide::Left));
    assert_eq!(desktop.group_members(views[1]), views[..2]);
    assert_eq!(desktop.column_runs(workspace).len(), 2);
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
    for position in ["top", "bottom"] {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/tabs.lua"),
            format!("sweets.tabs({{position=\"{position}\"}})").as_bytes(),
        )
        .expect("config");
        desktop.replace_tabs(config.tabs());
        for (height, bar, gap) in [(1, 0, 0), (10, 9, 0), (26, 24, 1), (700, 24, 4)] {
            let slot = LayoutRect::new((12, 15), (500, height));
            let assignments = projection.assignments(vec![slot], &desktop);
            assert_eq!(assignments.len(), 2);
            for assignment in assignments {
                let content_y = if position == "top" {
                    15 + bar + gap
                } else {
                    15
                };
                let bar_y = if position == "top" {
                    15
                } else {
                    15 + height - bar
                };
                assert_eq!(
                    assignment.target,
                    LayoutRect::new((12, content_y), (500, height - bar - gap))
                );
                assert_eq!(
                    assignment.tab_reservation.slot_around(assignment.target),
                    slot
                );
                assert_eq!(
                    assignment.tab_reservation.bar_for(assignment.target),
                    LayoutRect::new((12, bar_y), (500, bar))
                );
            }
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

#[test]
fn user_workspace_moves_carry_raw_group_order_and_dormant_members() {
    for layout in LayoutKind::ALL {
        let (mut desktop, views, source) = desktop(4);
        let original = group(&mut desktop, &views[..3]);
        desktop.set_layout(layout);
        assert!(desktop.set_minimized(views[0], true));
        desktop.focus(views[2]);
        let target = crate::desktop::WorkspaceId::from_number(2).expect("number");
        assert!(desktop.move_focused_to_workspace(target, false));
        assert_eq!(
            desktop.workspace(source).expect("source").tiled_order,
            [views[3]]
        );
        assert_eq!(
            desktop
                .workspace(target.into())
                .expect("target")
                .tiled_order,
            views[..3]
        );
        for id in &views[..3] {
            assert_eq!(desktop.view(*id).expect("member").group, Some(original));
            assert_eq!(desktop.workspace_for_view(*id), Some(target.into()));
        }
        assert!(desktop.switch_workspace(target));
        assert_eq!(desktop.focused(), Some(views[2]));
        assert!(!desktop.is_visible(views[1]));
        assert!(desktop.set_minimized(views[0], false));
        assert_eq!(
            desktop.tiled_projection(target.into()).len(),
            1,
            "{layout:?}"
        );
    }
}

#[test]
fn output_user_moves_carry_group_but_named_window_moves_detach_only_one() {
    let (mut desktop, views, _) = desktop(3);
    let original = group(&mut desktop, &views);
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", LayoutRect::new((0, 0), (1000, 700))),
        OutputDescriptor::test("right", LayoutRect::new((1000, 0), (900, 600))),
        OutputDescriptor::test("third", LayoutRect::new((1900, 0), (700, 500))),
    ]);
    desktop.focus(views[1]);
    assert!(desktop.move_focused_to_output(
        Direction::Right,
        crate::desktop::OutputMoveWorkspace::Visible
    ));
    assert!(
        views
            .iter()
            .all(|id| desktop.output_name_for_view(*id) == Some("right"))
    );
    assert_eq!(desktop.focused(), Some(views[1]));
    assert_eq!(
        desktop.move_view_to_output_name(views[1], "third"),
        Some(true)
    );
    assert_eq!(desktop.view(views[1]).expect("moved").group, None);
    for id in [views[0], views[2]] {
        assert_eq!(desktop.output_name_for_view(id), Some("right"));
        assert_eq!(desktop.view(id).expect("survivor").group, Some(original));
    }
}

#[test]
fn lifted_group_is_one_visible_overlay_and_cancel_restores_one_slot() {
    for layout in crate::layout::LayoutKind::ALL {
        let (mut desktop, views, workspace) = desktop(4);
        desktop.set_layout(layout);
        let original = group(&mut desktop, &views[..3]);
        assert!(desktop.set_minimized(views[0], true));
        desktop.focus(views[2]);
        let grab = desktop
            .begin_tiled_move(views[2], crate::desktop::TiledMoveAnchor::Preserve)
            .expect("lift");
        assert_eq!(
            desktop
                .tiled_projection(workspace)
                .views()
                .collect::<Vec<_>>(),
            [views[3]]
        );
        assert!(desktop.is_visible(views[2]));
        assert!(desktop.stacking_top_to_bottom().any(|id| id == views[2]));
        assert_eq!(desktop.group_shown(views[1]), Some(views[2]));
        let all = desktop.group_memberships();
        for (index, id) in views[..3].iter().enumerate() {
            let expected = GroupMembership {
                locked: false,
                id: original,
                index,
                shown: *id == views[2],
            };
            assert_eq!(all.get(id), Some(&expected));
            assert_eq!(desktop.group_membership(*id), Some(expected));
        }
        assert!(!desktop.stacking_top_to_bottom().any(|id| id == views[1]));
        let bar = desktop.tab_bar(views[2]).expect("drag chrome");
        assert_eq!(bar.members, views[1..3]);
        assert_eq!(bar.all_members, views[..3]);
        desktop.cancel_tiled_move(&grab);
        assert_eq!(desktop.tiled_projection(workspace).len(), 2);
        assert_eq!(
            desktop.view(views[1]).expect("member").group,
            Some(original)
        );
        assert_eq!(
            desktop.workspace(workspace).expect("record").tiled_order,
            views
        );
    }
}

#[test]
fn group_drop_carries_middle_focused_member_and_joins_target_bar() {
    let (mut desktop, views, workspace) = desktop(5);
    group(&mut desktop, &views[..3]);
    let target_group = group(&mut desktop, &views[3..]);
    desktop.focus(views[1]);
    let grab = desktop
        .begin_tiled_move(views[1], crate::desktop::TiledMoveAnchor::Preserve)
        .expect("lift");
    desktop.mark_move_overlay_moved(views[1]);
    assert!(
        desktop
            .finish_tiled_move(
                &grab,
                (500.0, 10.0),
                Some(TabDrop {
                    member: views[3],
                    side: TabDropSide::After
                })
            )
            .is_some()
    );
    assert_eq!(desktop.tiled_projection(workspace).len(), 1);
    assert!(
        views
            .iter()
            .all(|id| desktop.view(*id).expect("member").group == Some(target_group))
    );
    assert_eq!(
        desktop.workspace(workspace).expect("record").tiled_order,
        [views[3], views[0], views[1], views[2], views[4]]
    );
    assert_eq!(desktop.focused(), Some(views[1]));
}

#[test]
fn dropping_a_group_leaves_a_detached_tab_in_its_slot() {
    let (mut desktop, views, workspace) = desktop(5);
    let [moving, survivor, detached, target, target_peer] = views[..] else {
        panic!("expected five tiles");
    };
    group(&mut desktop, &[moving, survivor, detached]);
    let target_group = group(&mut desktop, &[target, target_peer]);
    desktop.focus(moving);
    let grab = desktop
        .begin_tiled_move(moving, crate::desktop::TiledMoveAnchor::Preserve)
        .expect("lift");
    desktop.mark_move_overlay_moved(moving);
    desktop.detach_group(detached);

    desktop
        .finish_tiled_move(
            &grab,
            (500.0, 10.0),
            Some(TabDrop {
                member: target,
                side: TabDropSide::After,
            }),
        )
        .expect("drop");

    assert_eq!(desktop.view(detached).expect("detached tab").group, None);
    assert_eq!(
        desktop.view(survivor).expect("survivor").group,
        Some(target_group)
    );
    assert_eq!(
        desktop.workspace(workspace).expect("record").tiled_order,
        [detached, target, moving, survivor, target_peer]
    );
}

#[test]
fn tab_tearoff_detaches_the_pressed_member_after_focus_changes() {
    let (mut desktop, views, workspace) = desktop(3);
    let original = group(&mut desktop, &views);
    desktop.focus(views[2]);
    assert!(desktop.leave_group_member(views[1]));
    assert_eq!(desktop.focused(), Some(views[2]));
    assert_eq!(desktop.view(views[1]).expect("pressed").group, None);
    for id in [views[0], views[2]] {
        assert_eq!(desktop.view(id).expect("survivor").group, Some(original));
    }
    assert_eq!(
        desktop.workspace(workspace).expect("order").tiled_order,
        [views[0], views[2], views[1]]
    );
}

#[test]
fn pending_group_reuses_weighted_slot_and_reserves_singleton_bar_before_map() {
    for layout in [
        LayoutKind::Tile,
        LayoutKind::Columns,
        LayoutKind::Grid,
        LayoutKind::Scrolling,
    ] {
        for (hide_single, count) in [(false, 1), (true, 1), (false, 2), (true, 2)] {
            let (mut desktop, views, workspace) = desktop(count);
            desktop.set_layout(layout);
            let config = sweets_config::load_source(std::path::Path::new("/test/tabs.lua"),
                format!("sweets.tabs({{hide_when_single={hide_single}}}); sweets.border({{width=8,smart=true}})").as_bytes()).expect("config");
            desktop.replace_tabs(config.tabs());
            desktop.border = crate::layout::LayoutBorder::from_config(config.border());
            desktop.focus(views[0]);
            desktop.group_toggle();
            if count == 2 {
                desktop.resize_focused(
                    super::super::ResizeAxis::Horizontal,
                    super::super::ResizeDirection::Grow,
                );
            }
            let shown = desktop.target(views[0]).expect("slot");
            let pending = desktop.create_view(false).expect("pending");
            let placement = desktop
                .resolve_opening_group(pending, Default::default())
                .expect("focused group");
            desktop.stage_opening_group(pending, Some(placement));
            assert_eq!(
                desktop.workspace(workspace).expect("workspace").tiled_order,
                views
            );
            let preview = desktop.initial_target(pending).expect("prospective slot");
            assert_eq!(preview.size.0, shown.size.0);
            assert_eq!(
                preview.location.1,
                shown.location.1 + if hide_single { 28 } else { 0 }
            );
            let content_preview = desktop.initial_content_target(pending);
            assert!(desktop.map_view(pending));
            assert_eq!(desktop.content_target(pending), content_preview);
            assert_eq!(desktop.target(pending), Some(preview));
            assert_eq!(desktop.group_members(pending), [views[0], pending]);
            assert_eq!(
                desktop.view(pending).expect("view").column,
                desktop.view(views[0]).expect("anchor").column
            );
        }
    }
}

#[test]
fn pending_tab_end_joins_the_live_raw_tail_after_reload() {
    let (mut desktop, views, workspace) = desktop(4);
    group(&mut desktop, &views[..3]);
    desktop.focus(views[0]);
    assert!(desktop.set_minimized(views[2], true));
    let end = sweets_config::load_source(
        std::path::Path::new("/test/tabs.lua"),
        br#"sweets.tabs({ new_tab_position = "end" })"#,
    )
    .expect("config");
    assert!(!desktop.replace_tabs(end.tabs()));

    let pending = desktop.create_view(false).expect("pending");
    let placement = desktop
        .resolve_opening_group(pending, desktop.opening_group_position())
        .expect("focused group");
    desktop.stage_opening_group(pending, Some(placement));
    let earlier_map = desktop.create_view(false).expect("second pending view");
    let earlier_placement = desktop
        .resolve_opening_group(earlier_map, desktop.opening_group_position())
        .expect("focused group");
    desktop.stage_opening_group(earlier_map, Some(earlier_placement));

    assert!(!desktop.replace_tabs(sweets_config::TabsConfig::default()));
    assert!(desktop.map_view_with_focus(earlier_map, false));
    assert!(desktop.map_view_with_focus(pending, false));
    assert_eq!(
        desktop.group_members(pending),
        [views[0], views[1], views[2], earlier_map, pending]
    );
    assert_eq!(desktop.group_shown(pending), Some(views[0]));

    let future = desktop.create_view(false).expect("future view");
    let future_placement = desktop
        .resolve_opening_group(future, desktop.opening_group_position())
        .expect("focused group");
    desktop.stage_opening_group(future, Some(future_placement));
    assert!(desktop.map_view_with_focus(future, false));
    assert_eq!(
        desktop.workspace(workspace).expect("workspace").tiled_order,
        [
            views[0],
            future,
            views[1],
            views[2],
            earlier_map,
            pending,
            views[3]
        ],
    );
}

#[test]
fn retained_group_placement_survives_remap_but_never_recreates_a_dissolved_group() {
    let (mut desktop, views, _) = desktop(1);
    desktop.group_toggle();
    let pending = desktop.create_view(false).expect("pending");
    let retained = desktop
        .resolve_opening_group(pending, Default::default())
        .expect("focused group");
    desktop.stage_opening_group(pending, Some(retained));
    desktop.map_view(pending);
    desktop.unmap_view(pending);
    desktop.stage_opening_group(pending, Some(retained));
    desktop.map_view(pending);
    assert_eq!(desktop.group_members(pending), [views[0], pending]);
    desktop.unmap_view(pending);
    desktop.focus(views[0]);
    desktop.group_toggle();
    desktop.group_toggle(); // same anchor, new group identity
    desktop.stage_opening_group(pending, Some(retained));
    desktop.map_view(pending);
    assert!(desktop.group_members(pending).is_empty());
    assert_eq!(desktop.group_members(views[0]), [views[0]]);
}

#[test]
fn locked_destination_refuses_join_and_revalidates_a_pending_opening() {
    let (mut desktop, views, _) = desktop(3);
    let original = group(&mut desktop, &views[..2]);
    desktop.focus(views[0]);
    let pending = desktop.create_view(false).expect("pending");
    let placement = desktop
        .resolve_opening_group(pending, Default::default())
        .expect("placement");
    desktop.stage_opening_group(pending, Some(placement));
    assert!(desktop.group_lock_toggle());
    desktop.focus(views[2]);
    assert!(!desktop.group_join(Direction::Left));
    assert!(desktop.map_view(pending));
    assert!(desktop.group_membership(pending).is_none());
    assert_eq!(desktop.group_members(views[0]), views[..2]);
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    let next = desktop.create_view(false).expect("next");
    let placement = desktop.resolve_opening_group(next, Default::default());
    desktop.stage_opening_group(next, placement);
    assert!(desktop.map_view(next));
    assert_eq!(desktop.group_membership(next).expect("joined").id, original);
}

#[test]
fn locked_bar_refuses_tiled_and_floating_drops_before_mutation() {
    let (mut desktop, views, _) = desktop(3);
    let original = group(&mut desktop, &views[..2]);
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    let grab = desktop
        .begin_tiled_move(views[2], crate::desktop::TiledMoveAnchor::Preserve)
        .expect("lift");
    desktop.mark_move_overlay_moved(views[2]);
    desktop.finish_tiled_move(
        &grab,
        (500.0, 10.0),
        Some(TabDrop {
            member: views[0],
            side: TabDropSide::After,
        }),
    );
    assert!(desktop.group_membership(views[2]).is_none());
    assert!(desktop.set_view_floating(views[2], true, (300, 200)));
    assert_eq!(
        desktop.join_floating_on_tab(
            views[2],
            TabDrop {
                member: views[0],
                side: TabDropSide::After
            }
        ),
        None
    );
    assert!(desktop.is_floating(views[2]));
    assert_eq!(
        desktop.group_membership(views[0]).expect("group").id,
        original
    );
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    assert!(
        desktop
            .join_floating_on_tab(
                views[2],
                TabDrop {
                    member: views[0],
                    side: TabDropSide::After
                }
            )
            .is_some()
    );
    assert_eq!(
        desktop.group_membership(views[2]).expect("joined").id,
        original
    );
}

#[test]
fn scrolling_consume_obeys_lock_while_expel_and_selection_remain_available() {
    let (mut desktop, views, _) = desktop(3);
    desktop.set_layout(LayoutKind::Scrolling);
    let original = group(&mut desktop, &views[..2]);
    desktop.focus(views[1]);
    assert!(desktop.group_lock_toggle());
    assert_eq!(
        desktop.tab_step(views[1], CycleDirection::Next),
        Some(views[0])
    );
    assert!(desktop.consume_or_expel(super::super::ColumnSide::Right));
    assert!(desktop.group_membership(views[1]).is_none());
    assert!(!desktop.consume_or_expel(super::super::ColumnSide::Left));
    assert!(desktop.group_membership(views[0]).expect("survivor").locked);
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    desktop.focus(views[1]);
    assert!(desktop.consume_or_expel(super::super::ColumnSide::Left));
    assert_eq!(
        desktop.group_membership(views[1]).expect("returned").id,
        original
    );
}

#[test]
fn split_runs_inherit_lock_and_dissolution_retires_only_the_dead_identity() {
    let (mut desktop, views, workspace) = desktop(4);
    let original = group(&mut desktop, &views[..3]);
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    desktop
        .workspace_mut(workspace)
        .expect("workspace")
        .tiled_order = vec![views[0], views[3], views[1], views[2]];
    desktop.retile_workspace(workspace);
    let split = desktop.group_membership(views[1]).expect("split");
    assert_ne!(split.id, original);
    assert!(split.locked);
    assert!(desktop.group_membership(views[0]).expect("original").locked);
    desktop.focus(views[1]);
    assert!(desktop.group_toggle());
    assert!(!desktop.locked_groups.contains(&split.id));
    assert!(desktop.locked_groups.contains(&original));
    desktop.focus(views[0]);
    assert!(desktop.group_toggle());
    assert!(desktop.locked_groups.is_empty());
}

#[test]
fn lock_survives_dormancy_and_group_moves_but_refuses_remembered_returns() {
    let (mut desktop, views, _) = desktop(3);
    let original = group(&mut desktop, &views[..2]);
    assert!(desktop.set_view_floating(views[1], true, (300, 200)));
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    assert!(desktop.set_view_floating(views[1], false, (300, 200)));
    assert!(desktop.group_membership(views[1]).is_none());
    assert!(desktop.set_minimized(views[0], true));
    let dormant = desktop.group_membership(views[0]).expect("dormant");
    assert!(dormant.locked);
    assert!(!dormant.shown);
    assert!(desktop.set_minimized(views[0], false));
    desktop.focus(views[0]);
    assert!(desktop.move_focused_to_workspace(
        super::super::WorkspaceId::from_number(2).expect("workspace"),
        false
    ));
    let moved = desktop.group_membership(views[0]).expect("moved");
    assert_eq!(moved.id, original);
    assert!(moved.locked);
    assert!(desktop.unmap_view(views[0]));
    assert!(desktop.locked_groups.is_empty());
}

#[test]
fn one_locked_group_does_not_lock_its_neighbor_or_lose_state_on_output_removal() {
    let (mut desktop, views, _) = desktop(4);
    let locked = group(&mut desktop, &views[..2]);
    let open = group(&mut desktop, &views[2..]);
    desktop.focus(views[0]);
    assert!(desktop.group_lock_toggle());
    desktop.focus(views[2]);
    let pending = desktop.create_view(false).expect("pending");
    let placement = desktop.resolve_opening_group(pending, Default::default());
    desktop.stage_opening_group(pending, placement);
    assert!(desktop.map_view(pending));
    assert_eq!(desktop.group_membership(pending).expect("joined").id, open);
    desktop.sync_outputs(vec![
        OutputDescriptor::test("test", LayoutRect::new((0, 0), (1000, 700))),
        OutputDescriptor::test("right", LayoutRect::new((1000, 0), (900, 600))),
    ]);
    desktop.focus(views[2]);
    assert!(desktop.move_focused_to_output(
        Direction::Right,
        crate::desktop::OutputMoveWorkspace::Visible,
    ));
    desktop.focus(views[0]);
    assert!(desktop.move_focused_to_output(
        Direction::Right,
        crate::desktop::OutputMoveWorkspace::Visible,
    ));
    desktop.sync_outputs(vec![OutputDescriptor::test(
        "test",
        LayoutRect::new((0, 0), (1000, 700)),
    )]);
    for member in &views[..2] {
        let group = desktop.group_membership(*member).expect("locked survivor");
        assert_eq!(group.id, locked);
        assert!(group.locked);
    }
    for member in [views[2], views[3], pending] {
        let group = desktop.group_membership(member).expect("open survivor");
        assert_eq!(group.id, open);
        assert!(!group.locked);
    }
}

#[test]
fn tab_reorder_and_first_drag_return_use_the_same_member_boundaries() {
    for from in 0..4 {
        for to in 0..4 {
            for side in [TabDropSide::Before, TabDropSide::After] {
                for detached in [false, true] {
                    if detached && from == to {
                        continue;
                    }
                    let (mut desktop, views, workspace) = desktop(4);
                    let original = group(&mut desktop, &views);
                    let id = views[from];
                    desktop.focus(id);
                    let target = TabDrop {
                        member: views[to],
                        side,
                    };
                    let insertion = to + usize::from(side == TabDropSide::After);
                    let mut expected = views.clone();
                    expected.remove(from);
                    expected.insert(insertion - usize::from(from < insertion), id);
                    if detached {
                        assert!(desktop.leave_group_member(id));
                        let grab = desktop
                            .begin_tiled_move(id, crate::desktop::TiledMoveAnchor::Preserve)
                            .expect("lift");
                        desktop.mark_move_overlay_moved(id);
                        assert!(
                            desktop
                                .finish_tiled_move(&grab, (500.0, 10.0), Some(target))
                                .is_some()
                        );
                    } else {
                        assert!(desktop.group_lock_toggle());
                        assert_eq!(desktop.reorder_tab(id, target), expected != views);
                        assert!(desktop.group_membership(id).expect("member").locked);
                    }
                    assert_eq!(
                        desktop.workspace(workspace).expect("record").tiled_order,
                        expected
                    );
                    assert_eq!(desktop.focused(), Some(id));
                    assert!(views.iter().all(|member| {
                        desktop
                            .group_membership(*member)
                            .is_some_and(|membership| membership.id == original)
                    }));
                }
            }
        }
    }
}

#[test]
fn tab_reorder_preserves_dormant_members_and_refuses_a_stale_target() {
    let (mut desktop, views, workspace) = desktop(4);
    group(&mut desktop, &views);
    desktop.focus(views[0]);
    assert!(desktop.set_minimized(views[1], true));
    let target = TabDrop {
        member: views[3],
        side: TabDropSide::After,
    };
    assert!(desktop.reorder_tab(views[0], target));
    assert_eq!(
        desktop.workspace(workspace).expect("record").tiled_order,
        [views[1], views[2], views[3], views[0]]
    );
    assert!(desktop.view(views[1]).expect("dormant").minimized);
    desktop.unmap_view(views[3]);
    assert!(!desktop.reorder_tab(views[0], target));
}

#[test]
fn suspension_excludes_only_tabs_that_can_never_be_visible() {
    let (mut desktop, views, _) = desktop(6);
    group(&mut desktop, &views[..3]);
    group(&mut desktop, &views[4..]);
    desktop.focus(views[5]);
    desktop.focus(views[1]);
    let excluded = |desktop: &DesktopState| {
        let groups = desktop.group_memberships();
        views
            .iter()
            .copied()
            .filter(|id| {
                let excluded =
                    desktop.xdg_membership(*id, &groups) == Some(XdgMembership::Excluded);
                assert_ne!(excluded, desktop.is_visible(*id));
                excluded
            })
            .collect::<Vec<_>>()
    };
    let inactive = [views[0], views[2], views[4]];
    assert_eq!(excluded(&desktop), inactive);
    // a lifted group still shows the tab being dragged
    let grab = desktop
        .begin_tiled_move(views[1], crate::desktop::TiledMoveAnchor::Preserve)
        .expect("lift");
    assert_eq!(excluded(&desktop), inactive);
    desktop.cancel_tiled_move(&grab);
    // the group falls back to another tab once the shown one is minimized
    assert!(desktop.set_minimized(views[1], true));
    assert_eq!(excluded(&desktop).len(), 3);
    assert!(excluded(&desktop).contains(&views[1]));
}
