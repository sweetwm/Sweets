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
        member: crate::desktop::ViewId,
    ) -> bool {
        self.join_drop_members(grab.view_id, grab.workspace, &grab.members, member)
    }

    pub(crate) fn join_floating_on_tab(
        &mut self,
        id: crate::desktop::ViewId,
        member: crate::desktop::ViewId,
    ) -> Option<bool> {
        let source = self.workspace_for_view(id)?;
        if !self.is_floating(id) || self.view(member)?.group.is_none() {
            return None;
        }
        if !self.set_view_floating(id, false, (1, 1)) {
            return None;
        }
        self.detach_group(id);
        self.clear_move_overlay(id);
        Some(self.join_drop_members(id, source, &[id], member))
    }

    fn join_drop_members(
        &mut self,
        id: crate::desktop::ViewId,
        source: crate::desktop::WorkspaceRef,
        members: &[crate::desktop::ViewId],
        member: crate::desktop::ViewId,
    ) -> bool {
        let Some(view) = self.view(member) else {
            return false;
        };
        let workspace = view.workspace;
        let Some(group) = view.group else {
            return false;
        };
        let weights = (
            view.stack_weight,
            view.grid_weight,
            view.column_weight,
            view.column_width,
        );
        let Some(index) = self
            .workspace(workspace)
            .and_then(|record| record.tiled_order.iter().position(|id| *id == member))
            .map(|index| index + 1)
        else {
            return false;
        };
        let changed = workspace != source;
        if changed {
            let output = self.output_id_for_workspace(workspace);
            // nn ungrouped tab drag carries one, a body drag carries its entire run
            let moved = if self.view(id).and_then(|view| view.group).is_some() {
                self.move_view_between_workspaces_at(
                    id,
                    workspace,
                    output,
                    TiledEntry::Group(Some(index), group),
                    FloatingMigration::Translate,
                )
            } else {
                self.move_view_between_workspaces_at(
                    id,
                    workspace,
                    output,
                    TiledEntry::GroupRestored(index, group),
                    FloatingMigration::Translate,
                )
            };
            if !moved {
                tracing::debug!(
                    ?id,
                    ?member,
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
                view.stack_weight = weights.0;
                view.grid_weight = weights.1;
                view.column_weight = weights.2;
                view.column_width = weights.3;
            }
        }
        self.retile_workspace(source);
        self.retile_workspace(workspace);
        self.reveal_view(id);
        changed
    }
}

/// apply raw insertion before removal, omitting members no longer in the order
pub(super) fn reorder_drop_members(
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
