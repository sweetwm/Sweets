use super::{TiledMove, TiledMoveFinish, candidate::drop_candidate};
use crate::{
    desktop::{
        DesktopState, OutputId, WorkspaceId, WorkspaceRef,
        scrolling::{StripEntry, StripTarget},
        workspace::{FloatingMigration, TiledEntry},
    },
    layout::{LayoutKind, LayoutRect},
};

/// where a tiled drag lands if it is let go now
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum TiledDrop {
    /// into another workspace, shown on `output`
    Enter {
        output: OutputId,
        workspace: WorkspaceId,
        entry: DropEntry,
    },
    /// somewhere on its own strip, None when nothing else is on it
    OwnStrip(Option<StripTarget>),
    Reorder {
        from: usize,
        insertion: usize,
    },
}

/// where a view entering another workspace goes in its order
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum DropEntry {
    Strip(StripTarget),
    Index(usize),
}

impl DesktopState {
    pub(in crate::desktop) fn resolve_tiled_drop(
        &mut self,
        grab: &TiledMove,
        point: (f64, f64),
    ) -> Option<TiledDrop> {
        let visual = self
            .tiled_move_visual
            .filter(|visual| visual.view_id == grab.view_id)?
            .target;
        // a press that never moved is a click, which must not re-place or reveal
        let travelled = self.dragged_view() == Some(grab.view_id);
        if let Some((output, workspace, _)) = self.output_workspace_at(point)
            && WorkspaceRef::from(workspace) != grab.workspace
            && !grab.workspace.is_special()
        {
            let entry = match self.strip_target(workspace.into(), point) {
                Some(target) => DropEntry::Strip(target),
                None => DropEntry::Index(
                    self.prospective_index_at(workspace.into(), grab.view_id, point, 0)
                        .unwrap_or(0),
                ),
            };
            return Some(TiledDrop::Enter {
                output,
                workspace,
                entry,
            });
        }
        let own_strip = self
            .workspace(grab.workspace)
            .is_some_and(|record| record.layout == LayoutKind::Scrolling);
        if travelled && own_strip {
            return Some(TiledDrop::OwnStrip(
                self.strip_target(grab.workspace, point),
            ));
        }
        let from = self
            .workspace(grab.workspace)?
            .tiled_order
            .iter()
            .position(|id| *id == grab.view_id)?;
        Some(TiledDrop::Reorder {
            from,
            insertion: self.reorder_insertion(grab, from, visual).unwrap_or(from),
        })
    }

    pub(crate) fn finish_tiled_move(
        &mut self,
        grab: &TiledMove,
        point: (f64, f64),
    ) -> Option<TiledMoveFinish> {
        let visual_target = self
            .tiled_move_visual
            .filter(|visual| visual.view_id == grab.view_id)
            .map(|visual| visual.target)?;
        let drop = self.resolve_tiled_drop(grab, point);
        if !self.clear_tiled_move_visual(grab.view_id) {
            return None;
        }
        self.clear_move_overlay(grab.view_id);
        let finish = |workspace_changed| TiledMoveFinish {
            workspace_changed,
            released_outer: visual_target,
        };
        match drop {
            Some(TiledDrop::Enter {
                output,
                workspace,
                entry,
            }) => {
                let entry = match entry {
                    DropEntry::Index(index) => TiledEntry::At(index),
                    DropEntry::Strip(target) => {
                        match self.strip_entry(workspace.into(), target.drop) {
                            Some(StripEntry::Column(index)) => TiledEntry::At(index),
                            Some(StripEntry::Join { index, column }) => {
                                TiledEntry::Joined(index, column)
                            }
                            None => TiledEntry::At(0),
                        }
                    }
                };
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
                return Some(finish(changed));
            }
            Some(TiledDrop::OwnStrip(target)) => {
                if self.drop_onto_own_strip(
                    grab.view_id,
                    grab.workspace,
                    target.map(|target| target.drop),
                ) {
                    self.retile_workspace(grab.workspace);
                    self.reveal_view(grab.view_id);
                } else {
                    self.retile_workspace(grab.workspace);
                }
            }
            Some(TiledDrop::Reorder { from, insertion }) => {
                if from != insertion
                    && let Some(workspace) = self.workspace_mut(grab.workspace)
                {
                    workspace.tiled_order.remove(from);
                    workspace
                        .tiled_order
                        .insert(insertion.min(workspace.tiled_order.len()), grab.view_id);
                }
                self.retile_workspace(grab.workspace);
            }
            None => self.retile_workspace(grab.workspace),
        }
        Some(finish(false))
    }

    /// the index a same workspace drop reorders to, None when it stays
    fn reorder_insertion(
        &self,
        grab: &TiledMove,
        from: usize,
        visual: LayoutRect,
    ) -> Option<usize> {
        if grab.layout == LayoutKind::Monocle {
            return None;
        }
        let live_order = &self.workspace(grab.workspace)?.tiled_order;
        let projection = self.project_tiled_order(live_order, Some(grab.view_id), None);
        let live_slots = projection.views().collect::<Vec<_>>();
        let (target, crossed) = drop_candidate(grab, &live_slots, visual)?;
        let to = live_order.iter().position(|id| *id == target)?;
        if from == to {
            return None;
        }
        if grab.layout == LayoutKind::Deck {
            // every stack member shares one slot, so only the divider reorders
            let masters = self.master_area_len(grab.workspace, projection.len());
            let from_slot = projection.index_before(from);
            let to_slot = projection.index_before(to);
            match (from_slot < masters, to_slot < masters, crossed) {
                (true, false, true) => {
                    return projection.slots.get(masters).map(|slot| slot.end);
                }
                (false, true, true) => return Some(to),
                (true, true, _) => {}
                _ => return None,
            }
        }
        let after_target = if from < to { crossed } else { !crossed };
        let target_after_removal = if from < to { to - 1 } else { to };
        Some(target_after_removal.saturating_add(usize::from(after_target)))
    }

    pub(crate) fn tiled_drop_hint(
        &mut self,
        grab: &TiledMove,
        point: (f64, f64),
    ) -> Option<(String, LayoutRect)> {
        let drop = self.resolve_tiled_drop(grab, point)?;
        let (output, rect) = match &drop {
            TiledDrop::Enter {
                output,
                workspace,
                entry,
            } => {
                let rect = match entry {
                    DropEntry::Strip(target) => target.shape(),
                    DropEntry::Index(index) => {
                        self.prospective_slot((*workspace).into(), grab.view_id, *index)?
                    }
                };
                (Some(*output), rect)
            }
            TiledDrop::OwnStrip(target) => (
                self.output_id_for_workspace(grab.workspace),
                match target {
                    Some(target) => target.shape(),
                    None => self.workspace(grab.workspace)?.last_bounds?,
                },
            ),
            TiledDrop::Reorder { from, insertion } => {
                let record = self.workspace(grab.workspace)?;
                let mut order = record.tiled_order.clone();
                order.remove(*from);
                order.insert((*insertion).min(order.len()), grab.view_id);
                let projection = self.project_tiled_order(&order, Some(grab.view_id), None);
                let index = projection.views().position(|id| id == grab.view_id)?;
                let slots = self.tiled_slots(grab.workspace, record.last_bounds?, &projection);
                (
                    self.output_id_for_workspace(grab.workspace),
                    *slots.get(index)?,
                )
            }
        };
        let name = self
            .outputs
            .iter()
            .find(|record| Some(record.id) == output)?
            .name
            .clone();
        (rect.size.0 > 0 && rect.size.1 > 0).then_some((name, rect))
    }
}
