//! mutations for the raw span owned by a pointer grab
use super::TiledMove;
use crate::desktop::{
    DesktopState,
    workspace::{FloatingMigration, TiledEntry},
};

impl DesktopState {
    pub(super) fn reorder_lifted_span(&mut self, grab: &TiledMove, insertion: usize) {
        self.reorder_drop_members(grab.workspace, &grab.members, insertion);
    }

    fn reorder_drop_members(
        &mut self,
        source: crate::desktop::WorkspaceRef,
        members: &[crate::desktop::ViewId],
        insertion: usize,
    ) {
        if let Some(workspace) = self.workspace_mut(source) {
            reorder_drop_members(&mut workspace.tiled_order, members, insertion);
        }
    }

    pub(super) fn join_dropped_group(
        &mut self,
        grab: &TiledMove,
        target: crate::desktop::TabDrop,
        floating_migration: FloatingMigration,
    ) -> bool {
        let mut members = self.group_members(grab.view_id);
        if members.is_empty() {
            members.push(grab.view_id);
        }
        members.retain(|id| grab.members.contains(id));
        self.join_drop_members(
            grab.view_id,
            grab.workspace,
            &members,
            target,
            floating_migration,
        )
    }

    pub(crate) fn join_floating_on_tab(
        &mut self,
        id: crate::desktop::ViewId,
        target: crate::desktop::TabDrop,
    ) -> Option<bool> {
        let source = self.workspace_for_view(id)?;
        if !self.is_floating(id) || !self.group_accepts_member(self.view(target.member)?.group?) {
            return None;
        }
        if !self.set_view_floating(id, false, (1, 1)) {
            return None;
        }
        self.detach_group(id);
        self.clear_move_overlay(id);
        Some(self.join_drop_members(id, source, &[id], target, FloatingMigration::Preserve))
    }

    fn join_drop_members(
        &mut self,
        id: crate::desktop::ViewId,
        source: crate::desktop::WorkspaceRef,
        members: &[crate::desktop::ViewId],
        target: crate::desktop::TabDrop,
        floating_migration: FloatingMigration,
    ) -> bool {
        let Some(view) = self.view(target.member) else {
            return false;
        };
        let workspace = view.workspace;
        let Some(group) = view.group else {
            return false;
        };
        if !self.group_accepts_member(group) {
            return false;
        }
        let weights = view.slot_weights();
        let width = view.column_width;
        let Some(index) = self.tab_drop_index(target) else {
            return false;
        };
        let changed = workspace != source;
        if changed {
            let output = self.output_id_for_workspace(workspace);
            // an ungrouped tab drag carries one, a body drag carries its entire run
            let entry = if self.view(id).and_then(|view| view.group).is_some() {
                TiledEntry::Group {
                    index: Some(index),
                    group,
                    members: Some(members),
                }
            } else {
                TiledEntry::GroupRestored(index, group)
            };
            if !self.move_view_between_workspaces_at(
                id,
                workspace,
                output.map(crate::desktop::workspace::WorkspaceOutput::Follow),
                entry,
                floating_migration,
            ) {
                tracing::debug!(
                    ?id,
                    member = ?target.member,
                    "group drop refused: workspace move was unavailable"
                );
                self.retile_workspace(source);
                return false;
            }
        } else {
            self.reorder_drop_members(source, members, index);
        }
        for id in members {
            if let Some(view) = self.views.iter_mut().find(|view| view.id == *id) {
                view.group = Some(group);
                view.column = None;
                view.set_slot_weights(weights);
                view.column_width = width;
            }
        }
        self.retile_workspace(source);
        self.retile_workspace(workspace);
        self.reveal_view(id);
        changed
    }
}

/// apply raw insertion before removal, omitting members no longer in the order
pub(in crate::desktop) fn reorder_drop_members(
    order: &mut Vec<crate::desktop::ViewId>,
    members: &[crate::desktop::ViewId],
    insertion: usize,
) {
    let before = order
        .iter()
        .take(insertion)
        .filter(|id| members.contains(id))
        .count();
    let ordered = order
        .iter()
        .copied()
        .filter(|id| members.contains(id))
        .collect::<Vec<_>>();
    order.retain(|id| !members.contains(id));
    let index = insertion.saturating_sub(before).min(order.len());
    order.splice(index..index, ordered);
}
