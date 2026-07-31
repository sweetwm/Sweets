use super::{TiledMove, TiledMoveFinish};
use crate::{
    desktop::{DesktopState, ViewId, WorkspaceId, workspace::FloatingMigration},
    layout::LayoutRect,
};

impl DesktopState {
    pub(crate) fn finish_tiled_move(
        &mut self,
        grab: &TiledMove,
        point: (f64, f64),
    ) -> Option<TiledMoveFinish> {
        if !self.clear_tiled_move_visual(grab.view_id) {
            return None;
        }
        self.clear_move_overlay(grab.view_id);
        let destination = self.output_workspace_at(point);
        if let Some((output, workspace, _)) = destination
            && workspace != grab.workspace
        {
            let index = self.tiled_drop_index(workspace, grab.view_id, point);
            let changed = self.move_view_between_workspaces_at(
                grab.view_id,
                workspace,
                Some(output),
                Some(index),
                FloatingMigration::Translate,
            );
            return Some(TiledMoveFinish {
                workspace_changed: changed,
            });
        }

        let target = grab
            .slots
            .iter()
            .find_map(|(id, slot)| contains(*slot, point).then_some(*id));
        let _reordered = target
            .filter(|target| *target != grab.view_id)
            .is_some_and(|target| self.place_tiled_at(grab, target));
        self.retile_workspace(grab.workspace);
        Some(TiledMoveFinish {
            workspace_changed: false,
        })
    }

    fn place_tiled_at(&mut self, grab: &TiledMove, target: ViewId) -> bool {
        let Some(workspace) = self.workspace_mut(grab.workspace) else {
            return false;
        };
        let Some(from) = workspace
            .tiled_order
            .iter()
            .position(|id| *id == grab.view_id)
        else {
            return false;
        };
        let Some(to) = workspace.tiled_order.iter().position(|id| *id == target) else {
            return false;
        };
        if from == to {
            return false;
        }

        workspace.tiled_order.remove(from);
        workspace
            .tiled_order
            .insert(to.min(workspace.tiled_order.len()), grab.view_id);
        true
    }

    fn tiled_drop_index(
        &self,
        workspace: WorkspaceId,
        dragged: ViewId,
        point: (f64, f64),
    ) -> usize {
        let Some(workspace) = self.workspace(workspace) else {
            return 0;
        };
        let tiled = workspace
            .tiled_order
            .iter()
            .copied()
            .filter(|id| *id != dragged && self.participates_in_tiled_layout(*id))
            .collect::<Vec<_>>();
        tiled
            .iter()
            .position(|id| self.target(*id).is_some_and(|slot| contains(slot, point)))
            .unwrap_or(tiled.len())
    }
}

fn contains(slot: LayoutRect, point: (f64, f64)) -> bool {
    point.0 >= f64::from(slot.location.0)
        && point.0 < f64::from(slot.location.0.saturating_add(slot.size.0))
        && point.1 >= f64::from(slot.location.1)
        && point.1 < f64::from(slot.location.1.saturating_add(slot.size.1))
}
