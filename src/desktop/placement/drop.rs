use super::{TiledMove, TiledMoveFinish};
use crate::{
    desktop::{
        DesktopState, ViewId, WorkspaceId, WorkspaceRef,
        scrolling::StripEntry,
        workspace::{FloatingMigration, TiledEntry},
    },
    layout::LayoutRect,
};

impl DesktopState {
    pub(crate) fn finish_tiled_move(
        &mut self,
        grab: &TiledMove,
        point: (f64, f64),
    ) -> Option<TiledMoveFinish> {
        let visual_target = self
            .tiled_move_visual
            .filter(|visual| visual.view_id == grab.view_id)
            .map(|visual| visual.target)?;
        if !self.clear_tiled_move_visual(grab.view_id) {
            return None;
        }
        // a press that never moved is a click, which must not re-place or reveal
        let travelled = self.dragged_view() == Some(grab.view_id);
        self.clear_move_overlay(grab.view_id);
        let destination = self.output_workspace_at(point);
        if let Some((output, workspace, _)) = destination
            && WorkspaceRef::from(workspace) != grab.workspace
            && !grab.workspace.is_special()
        {
            let entry = self.tiled_drop_entry(workspace, grab.view_id, point);
            let changed = self.move_view_between_workspaces_at(
                grab.view_id,
                workspace.into(),
                Some(output),
                entry,
                FloatingMigration::Translate,
            );
            if changed {
                self.reveal_view(grab.view_id);
            }
            return Some(TiledMoveFinish {
                workspace_changed: changed,
                released_outer: visual_target,
            });
        }

        if travelled && self.drop_onto_own_strip(grab.view_id, grab.workspace, point) {
            self.retile_workspace(grab.workspace);
            self.reveal_view(grab.view_id);
        } else {
            let _reordered = self.reorder_tiled_at(grab, visual_target);
            self.retile_workspace(grab.workspace);
        }
        Some(TiledMoveFinish {
            workspace_changed: false,
            released_outer: visual_target,
        })
    }

    fn reorder_tiled_at(&mut self, grab: &TiledMove, visual: LayoutRect) -> bool {
        if grab.layout == crate::layout::LayoutKind::Monocle {
            return false;
        }
        let Some(workspace) = self.workspace(grab.workspace) else {
            return false;
        };
        let Some(from) = workspace
            .tiled_order
            .iter()
            .position(|id| *id == grab.view_id)
        else {
            return false;
        };
        let live_order = workspace.tiled_order.clone();
        let Some((target, crossed)) = drop_candidate(grab, &live_order, visual) else {
            return false;
        };
        let Some(to) = live_order.iter().position(|id| *id == target) else {
            return false;
        };
        if from == to {
            return false;
        }
        let insertion = if grab.layout == crate::layout::LayoutKind::Deck {
            match (from, to, crossed) {
                (0, 1.., true) => 1,
                (1.., 0, true) => 0,
                _ => return false,
            }
        } else {
            let after_target = if from < to { crossed } else { !crossed };
            let target_after_removal = if from < to { to - 1 } else { to };
            target_after_removal.saturating_add(usize::from(after_target))
        };

        let Some(workspace) = self.workspace_mut(grab.workspace) else {
            return false;
        };
        workspace.tiled_order.remove(from);
        workspace
            .tiled_order
            .insert(insertion.min(workspace.tiled_order.len()), grab.view_id);
        true
    }

    /// where a cross-workspace drop enters. The release point is the whole
    /// query: a strip classifies it against its shown columns and any other
    /// layout asks which slot the view would take if let go there
    fn tiled_drop_entry(
        &mut self,
        workspace: WorkspaceId,
        dragged: ViewId,
        point: (f64, f64),
    ) -> TiledEntry {
        match self.strip_drop_entry(workspace.into(), point) {
            Some(StripEntry::Column(index)) => TiledEntry::At(index),
            Some(StripEntry::Join { index, column }) => TiledEntry::Joined(index, column),
            None => TiledEntry::At(
                self.prospective_index_at(workspace.into(), dragged, point, 0)
                    .unwrap_or(0),
            ),
        }
    }
}

fn drop_candidate(
    grab: &TiledMove,
    live_order: &[ViewId],
    visual: LayoutRect,
) -> Option<(ViewId, bool)> {
    let origin_center = rect_center_twice(grab.visual_origin);
    let visual_center = rect_center_twice(visual);
    let movement = (
        visual_center.0.saturating_sub(origin_center.0),
        visual_center.1.saturating_sub(origin_center.1),
    );
    if movement == (0, 0) {
        return None;
    }
    let horizontal = movement.0.unsigned_abs() >= movement.1.unsigned_abs();
    let toward_high = if horizontal {
        movement.0 > 0
    } else {
        movement.1 > 0
    };
    let origin_primary = if horizontal {
        origin_center.0
    } else {
        origin_center.1
    };
    let (visual_low, visual_high) = axis_edges(visual, horizontal);
    let leading = if toward_high { visual_high } else { visual_low };

    grab.slots
        .iter()
        .enumerate()
        .filter_map(|(index, (id, slot))| {
            if *id == grab.view_id || !live_order.contains(id) {
                return None;
            }
            let target_center = rect_center_twice(*slot);
            let target_primary = if horizontal {
                target_center.0
            } else {
                target_center.1
            };
            if (toward_high && target_primary <= origin_primary)
                || (!toward_high && target_primary >= origin_primary)
            {
                return None;
            }
            let (target_low, target_high) = axis_edges(*slot, horizontal);
            let span = target_high.saturating_sub(target_low);
            if span <= 0 {
                return None;
            }
            let entry = if toward_high { target_low } else { target_high };
            let penetration = if toward_high {
                leading.saturating_sub(entry)
            } else {
                entry.saturating_sub(leading)
            };
            if penetration < 0 {
                return None;
            }
            let orthogonal_overlap = orthogonal_overlap(visual, *slot, horizontal);
            if orthogonal_overlap <= 0 {
                return None;
            }
            let travel_rank = if toward_high {
                entry
            } else {
                entry.saturating_neg()
            };
            let progress = (penetration as f64 / span as f64).clamp(0.0, 1.0);
            Some((
                orthogonal_overlap,
                travel_rank,
                std::cmp::Reverse(index),
                *id,
                progress >= grab.reorder_ratio.value(),
            ))
        })
        .max_by_key(|(overlap, travel, index, _, _)| (*overlap, *travel, *index))
        .map(|(_, _, _, id, crossed)| (id, crossed))
}

fn axis_edges(rect: LayoutRect, horizontal: bool) -> (i64, i64) {
    let (location, size) = if horizontal {
        (rect.location.0, rect.size.0)
    } else {
        (rect.location.1, rect.size.1)
    };
    let low = i64::from(location);
    (low, low.saturating_add(i64::from(size.max(0))))
}

fn orthogonal_overlap(first: LayoutRect, second: LayoutRect, horizontal: bool) -> i64 {
    let (first_low, first_high) = axis_edges(first, !horizontal);
    let (second_low, second_high) = axis_edges(second, !horizontal);
    first_high
        .min(second_high)
        .saturating_sub(first_low.max(second_low))
        .max(0)
}

fn rect_center_twice(slot: LayoutRect) -> (i64, i64) {
    (
        i64::from(slot.location.0)
            .saturating_mul(2)
            .saturating_add(i64::from(slot.size.0)),
        i64::from(slot.location.1)
            .saturating_mul(2)
            .saturating_add(i64::from(slot.size.1)),
    )
}
