use super::{ColumnSide, LayoutKind, open, strip_desktop};
use crate::desktop::{CycleDirection, WorkspaceId};

fn workspace(number: u8) -> WorkspaceId {
    WorkspaceId::from_number(number).expect("valid workspace")
}

#[test]
fn column_moves_carry_raw_order_and_latent_sizing_through_other_layouts() {
    for mode in [
        sweets_config::WorkspaceMode::Shared,
        sweets_config::WorkspaceMode::PerMonitor,
    ] {
        for follow in [false, true] {
            let mut desktop = strip_desktop();
            desktop.replace_workspace_mode(mode);
            assert!(desktop.switch_workspace(workspace(2)));
            desktop.set_layout(LayoutKind::Tile);
            let peer = open(&mut desktop);
            assert!(desktop.switch_workspace(workspace(1)));
            let first = open(&mut desktop);
            let dormant = open(&mut desktop);
            assert!(desktop.consume_or_expel(ColumnSide::Left));
            let last = open(&mut desktop);
            assert!(desktop.consume_or_expel(ColumnSide::Left));
            assert!(
                desktop.resize_focused(super::ResizeAxis::Vertical, super::ResizeDirection::Grow)
            );
            assert!(desktop.set_minimized(dormant, true));
            let survivor = open(&mut desktop);
            desktop.focus(first);
            let members = [first, dormant, last];
            let before = members.map(|id| {
                let view = desktop.view(id).expect("mapped member");
                (view.column, view.column_width, view.column_weight)
            });
            assert!(desktop.move_focused_column_to_workspace(workspace(2), follow));
            assert_eq!(
                desktop.focused(),
                Some(if follow { first } else { survivor })
            );
            let target = desktop.workspace_for_view(peer).expect("destination");
            let order = &desktop.workspace(target).expect("workspace").tiled_order;
            assert_eq!(order, &[first, dormant, last, peer]);
            assert!(
                members
                    .iter()
                    .all(|id| desktop.workspace_for_view(*id) == Some(target))
            );
            assert_eq!(
                members.map(|id| {
                    let view = desktop.view(id).expect("retained member");
                    (view.column, view.column_width, view.column_weight)
                }),
                before
            );
            if !follow {
                assert!(desktop.switch_workspace(workspace(2)));
            }
            assert!(desktop.set_layout(LayoutKind::Scrolling));
            assert!(desktop.set_minimized(dormant, false));
            let runs = desktop.column_runs(target);
            assert_eq!(runs[0].members, members);
            assert_eq!(runs[1].members, [peer]);
            assert!(desktop.move_focused_column_to_workspace(workspace(1), true));
            assert_eq!(desktop.focused(), Some(first));
            assert_eq!(
                desktop
                    .workspace_for_view(survivor)
                    .and_then(|workspace| workspace.numbered())
                    .map(WorkspaceId::number),
                Some(1)
            );
            assert!(desktop.remove_view(last));
            assert!(desktop.move_focused_column_to_workspace(workspace(2), true));
            assert_eq!(
                desktop
                    .workspace_for_view(dormant)
                    .and_then(|workspace| workspace.numbered())
                    .map(WorkspaceId::number),
                Some(2)
            );
            assert!(desktop.view(last).is_none());
        }
    }
}

#[test]
fn column_moves_preserve_locked_tabs_without_joining_the_destination_group() {
    let mut desktop = strip_desktop();
    assert!(desktop.switch_workspace(workspace(2)));
    desktop.set_layout(LayoutKind::Scrolling);
    let peer = open(&mut desktop);
    assert!(desktop.group_toggle());
    assert!(desktop.group_lock_toggle());
    let destination_group = desktop.view(peer).expect("peer").group;
    assert!(desktop.switch_workspace(workspace(1)));
    let first = open(&mut desktop);
    let hidden = open(&mut desktop);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    let dormant = open(&mut desktop);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.group_toggle());
    assert!(desktop.group_lock_toggle());
    assert!(desktop.set_minimized(dormant, true));
    desktop.focus(first);
    let group = desktop.view(first).expect("tab").group.expect("group");
    assert!(desktop.move_focused_column_to_workspace(workspace(2), true));
    assert_eq!(desktop.group_members(first), [first, hidden, dormant]);
    assert_eq!(desktop.view(first).expect("tab").group, Some(group));
    assert_eq!(desktop.view(peer).expect("peer").group, destination_group);
    assert!(desktop.group_locked(group));
    assert!(!desktop.is_visible(hidden));
    let next = desktop
        .tab_target(crate::desktop::TabSelection::Cycle(CycleDirection::Next))
        .expect("next tab");
    assert!(desktop.focus(next));
    assert_eq!(desktop.focused(), Some(hidden));
    assert!(desktop.move_focused_column_to_workspace(workspace(1), true));
    assert_eq!(desktop.group_members(hidden), [first, hidden, dormant]);
    assert!(desktop.group_locked(group));
}

#[test]
fn resizing_a_moved_column_cannot_change_a_floating_members_remembered_width() {
    let mut desktop = strip_desktop();
    assert!(desktop.switch_workspace(workspace(2)));
    assert!(desktop.set_layout(LayoutKind::Scrolling));
    open(&mut desktop);
    assert!(desktop.switch_workspace(workspace(1)));
    let first = open(&mut desktop);
    let dormant = open(&mut desktop);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    let left_behind = open(&mut desktop);
    assert!(desktop.consume_or_expel(ColumnSide::Left));
    assert!(desktop.set_view_floating(left_behind, true, (300, 200)));
    assert!(desktop.set_minimized(dormant, true));
    desktop.focus(first);
    let width = desktop
        .view(left_behind)
        .expect("floating member")
        .column_width;
    assert!(desktop.move_focused_column_to_workspace(workspace(2), true));
    assert!(desktop.resize_focused(super::ResizeAxis::Horizontal, super::ResizeDirection::Grow));
    assert_eq!(
        desktop
            .view(left_behind)
            .expect("floating member")
            .column_width,
        width
    );
    assert_ne!(
        desktop.view(first).expect("moved member").column_width,
        width
    );
    assert_eq!(
        desktop.view(first).expect("moved member").column,
        desktop.view(dormant).expect("dormant member").column
    );
}
