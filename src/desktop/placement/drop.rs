use super::{MovePoint, TiledMove, TiledMoveFinish, candidate::drop_candidate};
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
    Join {
        target: crate::desktop::TabDrop,
    },
    /// somewhere on its own strip, None when nothing else is on it
    OwnStrip(Option<StripTarget>),
    Insert {
        index: usize,
    },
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
        point: impl Into<MovePoint>,
        tab: Option<crate::desktop::TabDrop>,
    ) -> Option<TiledDrop> {
        let point = point.into();
        let visual = self.move_drop_visual(grab)?;
        // a press that never moved is a click, which must not re-place or reveal
        let travelled = self.dragged_view() == Some(grab.view_id);
        let grouped = self
            .view(grab.view_id)
            .is_some_and(|view| view.group.is_some());
        if travelled
            && let Some(target) = tab.filter(|target| !grab.members.contains(&target.member))
            && self.accepts_tab_drop(grab.view_id, target)
        {
            return Some(TiledDrop::Join { target });
        }
        if let Some((output, workspace, _)) = self.move_destination(point)
            && WorkspaceRef::from(workspace) != grab.workspace
            && (!grab.workspace.is_special()
                || (travelled
                    && self
                        .output_id_for_workspace(grab.workspace)
                        .is_some_and(|host| host != output)))
        {
            let entry = match self
                .strip_target(workspace.into(), point.location)
                .map(|target| {
                    if grouped {
                        target.into_group_column()
                    } else {
                        target
                    }
                }) {
                Some(target) => DropEntry::Strip(target),
                None => DropEntry::Index(
                    self.prospective_index_at(workspace.into(), grab.view_id, point.location, 0)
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
                self.strip_target(grab.workspace, point.location)
                    .map(|target| {
                        if grouped {
                            target.into_group_column()
                        } else {
                            target
                        }
                    }),
            ));
        }
        if self.is_floating(grab.view_id) {
            return Some(TiledDrop::Insert {
                index: self
                    .prospective_index_at(grab.workspace, grab.view_id, point.location, 0)
                    .unwrap_or(0),
            });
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
        point: impl Into<MovePoint>,
        tab: Option<crate::desktop::TabDrop>,
    ) -> Option<TiledMoveFinish> {
        let visual_target = self.move_drop_visual(grab)?;
        if !self.is_focusable(grab.view_id) {
            return None;
        }
        let was_floating = self.is_floating(grab.view_id);
        let drop = self.resolve_tiled_drop(grab, point, tab);
        let floating_migration = if was_floating {
            let view = self.views.iter_mut().find(|view| view.id == grab.view_id)?;
            view.floating_geometry = view.target;
            view.mode = crate::desktop::ViewMode::Tiled;
            view.group = None;
            let workspace = self.workspace_mut(grab.workspace)?;
            workspace.floating_stack.retain(|id| *id != grab.view_id);
            workspace.tiled_order.push(grab.view_id);
            // pointer motion already placed the floating rectangle on the destination
            FloatingMigration::Preserve
        } else {
            if !self.clear_tiled_move_visual(grab.view_id) {
                return None;
            }
            FloatingMigration::Translate
        };
        self.clear_move_overlay(grab.view_id);
        let finish = |workspace_changed| TiledMoveFinish {
            workspace_changed,
            released_outer: visual_target,
        };
        match drop {
            Some(TiledDrop::Join { target }) => {
                let changed = self.join_dropped_group(grab, target, floating_migration);
                return Some(finish(changed));
            }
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
                    Some(crate::desktop::workspace::WorkspaceOutput::Follow(output)),
                    self.carry_group_entry(grab.view_id, entry),
                    floating_migration,
                );
                if changed {
                    self.reveal_view(grab.view_id);
                }
                return Some(finish(changed));
            }
            Some(TiledDrop::OwnStrip(target)) => {
                if if self
                    .view(grab.view_id)
                    .is_some_and(|view| view.group.is_some())
                {
                    let entry = target
                        .as_ref()
                        .and_then(|target| self.strip_entry(grab.workspace, target.drop));
                    let index = match entry {
                        Some(StripEntry::Column(index)) | Some(StripEntry::Join { index, .. }) => {
                            index
                        }
                        None => self
                            .workspace(grab.workspace)?
                            .tiled_order
                            .iter()
                            .position(|id| *id == grab.view_id)?,
                    };
                    self.reorder_lifted_span(grab, index);
                    true
                } else {
                    self.drop_onto_own_strip(
                        grab.view_id,
                        grab.workspace,
                        target.map(|target| target.drop),
                    )
                } {
                    self.retile_workspace(grab.workspace);
                    self.reveal_view(grab.view_id);
                } else {
                    self.retile_workspace(grab.workspace);
                }
            }
            Some(TiledDrop::Insert { index }) => {
                self.reorder_lifted_span(grab, index);
                self.retile_workspace(grab.workspace);
            }
            Some(TiledDrop::Reorder { from, insertion }) => {
                if from != insertion {
                    self.reorder_lifted_span(grab, insertion);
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
                    return projection.slots.get(masters).map(|slot| slot.end + 1);
                }
                (false, true, true) => return Some(to),
                (true, true, _) => {}
                _ => return None,
            }
        }
        let after_target = if from < to { crossed } else { !crossed };
        let (start, end) = projection.span_for(target)?;
        Some(if after_target { end + 1 } else { start })
    }

    pub(crate) fn tiled_drop_hint(
        &mut self,
        grab: &TiledMove,
        point: impl Into<MovePoint>,
        tab: Option<crate::desktop::TabDrop>,
    ) -> Option<(String, LayoutRect)> {
        let point = point.into();
        let drop = self.resolve_tiled_drop(grab, point, tab)?;
        let (output, rect) = match &drop {
            TiledDrop::Join { target } => {
                let workspace = self.workspace_for_view(target.member)?;
                (
                    self.output_id_for_workspace(workspace),
                    self.target(target.member)?,
                )
            }
            TiledDrop::Enter {
                output,
                workspace,
                entry,
            } => {
                let rect = match entry {
                    DropEntry::Strip(target) => target.shape(),
                    DropEntry::Index(index) => self.prospective_slot(
                        (*workspace).into(),
                        grab.view_id,
                        *index,
                        Some(self.move_destination(point)?.2),
                    )?,
                };
                (Some(*output), rect)
            }
            TiledDrop::OwnStrip(target) => (
                self.drawn_output_for_workspace(grab.workspace),
                match target {
                    Some(target) => target.shape(),
                    None => self.workspace(grab.workspace)?.last_bounds?,
                },
            ),
            TiledDrop::Insert { index } => (
                self.drawn_output_for_workspace(grab.workspace),
                self.prospective_slot(grab.workspace, grab.view_id, *index, None)?,
            ),
            TiledDrop::Reorder { from, insertion } => {
                let record = self.workspace(grab.workspace)?;
                let mut order = record.tiled_order.clone();
                let _ = from;
                super::group::reorder_drop_members(&mut order, &grab.members, *insertion);
                let projection = self.project_tiled_order(&order, Some(grab.view_id), None);
                let index = projection.views().position(|id| id == grab.view_id)?;
                let slots = self.tiled_slots(grab.workspace, record.last_bounds?, &projection);
                (
                    self.drawn_output_for_workspace(grab.workspace),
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
