//! membership lives on windows, runs and shown tabs are derived from window order
mod membership;
mod opening;
use super::{CycleDirection, DesktopState, Direction, ViewId, WorkspaceRef};
pub(crate) use membership::GroupMembership;
pub(crate) use opening::OpeningGroup;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct GroupId(u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TabSelection {
    Cycle(CycleDirection),
    Index(u16),
}

/// chrome sampled alongside a presented window, rather than from future policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabBar {
    pub(crate) group: GroupId,
    pub(crate) members: Vec<ViewId>,
    pub(crate) all_members: Vec<ViewId>,
    pub(crate) shown: ViewId,
    pub(crate) config: sweets_config::TabsConfig,
    pub(crate) height: u16,
    pub(crate) gap: u16,
}

impl DesktopState {
    pub(in crate::desktop) fn next_group(&mut self) -> Option<GroupId> {
        let next = self.next_group_id.checked_add(1)?;
        let id = GroupId(self.next_group_id);
        self.next_group_id = next;
        Some(id)
    }

    pub(super) fn shown_in(&self, mut members: impl Iterator<Item = ViewId>) -> Option<ViewId> {
        let first = members.next()?;
        let workspace = self.workspace_for_view(first)?;
        let focused = self.workspace(workspace).and_then(|record| record.focused);
        let mut shown = None;
        let mut newest = None;
        for id in std::iter::once(first).chain(members) {
            if focused == Some(id) {
                return Some(id);
            }
            let mark = self.view(id).and_then(|view| view.focus_mark);
            // equal recency chooses the last participant, as max_by_key does
            if shown.is_none() || mark >= newest {
                shown = Some(id);
                newest = mark;
            }
        }
        shown
    }

    pub(crate) fn group_members(&self, id: ViewId) -> Vec<ViewId> {
        self.group_order(id).unwrap_or_default().to_vec()
    }

    /// authoritative raw run, including dormant members
    fn group_order(&self, id: ViewId) -> Option<&[ViewId]> {
        let view = self.view(id)?;
        let group = view.group?;
        let workspace = self.workspace(view.workspace)?;
        let index = workspace
            .tiled_order
            .iter()
            .position(|member| *member == id)?;
        let matches = |id: &ViewId| self.view(*id).is_some_and(|view| view.group == Some(group));
        let start = workspace.tiled_order[..index]
            .iter()
            .rposition(|id| !matches(id))
            .map_or(0, |index| index + 1);
        let end = index
            + workspace.tiled_order[index..]
                .iter()
                .take_while(|id| matches(id))
                .count();
        Some(&workspace.tiled_order[start..end])
    }

    pub(crate) fn group_shown(&self, id: ViewId) -> Option<ViewId> {
        let view = self.view(id)?;
        view.group?;
        if let Some(visual) = self
            .tiled_move_visual
            .filter(|visual| self.lifted_member(id, *visual))
        {
            return Some(visual.view_id);
        }
        if !self.participates_in_tiled_layout(id) {
            return None;
        }
        self.shown_in(
            self.group_order(id)?
                .iter()
                .copied()
                .filter(|member| self.participates_in_tiled_layout(*member)),
        )
    }

    pub(crate) fn tab_bar(&self, id: ViewId) -> Option<TabBar> {
        let view = self.view(id)?;
        if self.is_covering(id) || view.tab_reservation.0 == 0 {
            return None;
        }
        let include = self
            .tiled_move_visual
            .filter(|visual| visual.view_id == id)
            .map(|_| id);
        let projection = self
            .workspace(view.workspace)
            .map(|record| self.project_tiled_order(&record.tiled_order, include, None))?;
        let slot = projection.slots.iter().find(|slot| slot.view == id)?;
        let group = slot.group?;
        if self.tabs.hide_when_single() && slot.members.len() == 1 {
            return None;
        }
        Some(TabBar {
            group,
            members: slot.members.clone(),
            all_members: self.group_members(id),
            shown: id,
            config: self.tabs.clone(),
            height: view.tab_reservation.0,
            gap: view.tab_reservation.1,
        })
    }

    pub(crate) fn replace_tabs(&mut self, tabs: sweets_config::TabsConfig) -> bool {
        if self.tabs == tabs {
            return false;
        }
        self.tabs = tabs;
        self.retile_all();
        true
    }

    pub(super) fn normalize_groups(&mut self, workspace: WorkspaceRef) {
        let Some(order) = self
            .workspace(workspace)
            .map(|record| record.tiled_order.clone())
        else {
            return;
        };
        let mut closed = Vec::new();
        let mut index = 0;
        while index < order.len() {
            let Some(old) = self.view(order[index]).and_then(|view| view.group) else {
                index += 1;
                continue;
            };
            let mut end = index;
            while end + 1 < order.len()
                && self.view(order[end + 1]).and_then(|view| view.group) == Some(old)
            {
                end += 1;
            }
            let group = if closed.contains(&old) {
                self.next_group()
            } else {
                Some(old)
            };
            closed.push(old);
            let first = order[index..=end]
                .iter()
                .copied()
                .find(|id| self.participates_in_tiled_layout(*id))
                .or(Some(order[index]));
            let weights = first.and_then(|id| self.view(id)).map(|view| {
                (
                    view.stack_weight,
                    view.grid_weight,
                    view.column_weight,
                    view.column_width,
                )
            });
            // A group owns one strip column, even when the layout changes later.
            let existing = first
                .and_then(|id| self.view(id))
                .and_then(|view| view.column);
            let shared = existing.is_some_and(|column| {
                order.iter().enumerate().any(|(i, id)| {
                    (i < index || i > end)
                        && self
                            .view(*id)
                            .is_some_and(|view| view.column == Some(column))
                })
            });
            let column = if shared || existing.is_none() {
                self.next_column()
            } else {
                existing.unwrap_or_else(|| self.next_column())
            };
            for id in &order[index..=end] {
                if let Some(view) = self.views.iter_mut().find(|view| view.id == *id) {
                    view.group = group;
                    view.column = Some(column);
                    if let Some((stack, grid, column_weight, width)) = weights {
                        view.stack_weight = stack;
                        view.grid_weight = grid;
                        view.column_weight = column_weight;
                        view.column_width = width;
                    }
                }
            }
            index = end + 1;
        }
    }

    fn group_action_view(&self, action: &str) -> Option<ViewId> {
        let focused = self.focused();
        let reason = match focused {
            None => Some("no focused window"),
            Some(id) if self.is_covering(id) => Some("covered"),
            Some(id) if !self.is_normal_tiled_participant(id) => Some("not a tiled window"),
            _ => None,
        };
        if let Some(reason) = reason {
            tracing::debug!(action, reason, "group action refused");
            return None;
        }
        focused
    }

    pub(crate) fn group_toggle(&mut self) -> bool {
        let Some(id) = self.group_action_view("group_toggle") else {
            return false;
        };
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        if self
            .workspace(workspace)
            .is_some_and(|record| record.layout == crate::layout::LayoutKind::Scrolling)
        {
            return self.toggle_strip_group(id);
        }
        let group = self.view(id).and_then(|view| view.group);
        if let Some(group) = group {
            for view in &mut self.views {
                if view.workspace == workspace && view.group == Some(group) {
                    view.group = None;
                    view.column = None;
                }
            }
        } else {
            let Some(group) = self.next_group() else {
                return false;
            };
            if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
                view.group = Some(group);
                view.column = None;
            }
        }
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn group_leave(&mut self) -> bool {
        let Some(id) = self.group_action_view("group_leave") else {
            return false;
        };
        self.leave_group_member(id)
    }

    pub(crate) fn leave_group_member(&mut self, id: ViewId) -> bool {
        if !self.is_normal_tiled_participant(id) || self.is_covering(id) {
            return false;
        }
        if self.view(id).is_none_or(|view| view.group.is_none()) {
            tracing::debug!(reason = "no group", "group action refused");
            return false;
        }
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let Some((_, end)) = self.tiled_projection(workspace).span_for(id) else {
            return false;
        };
        if let Some(record) = self.workspace_mut(workspace) {
            let Some(index) = record
                .tiled_order
                .iter()
                .position(|candidate| *candidate == id)
            else {
                return false;
            };
            record.tiled_order.remove(index);
            record
                .tiled_order
                .insert(end.min(record.tiled_order.len()), id);
        }
        self.detach_group(id);
        self.retile_workspace(workspace);
        true
    }

    pub(super) fn detach_group(&mut self, id: ViewId) {
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            if view.group.take().is_some() {
                view.column = None;
            }
        }
    }

    pub(crate) fn group_join(&mut self, direction: Direction) -> bool {
        let Some(id) = self.group_action_view("group_join") else {
            return false;
        };
        let Some(target) = self.group_neighbor(id, direction) else {
            tracing::debug!(?direction, reason = "no neighbour", "group action refused");
            return false;
        };
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let Some(group) = self
            .view(target)
            .and_then(|view| view.group)
            .or_else(|| self.next_group())
        else {
            return false;
        };
        self.detach_group(id);
        let Some(weights) = self.view(target).map(|view| {
            (
                view.stack_weight,
                view.grid_weight,
                view.column_weight,
                view.column,
                view.column_width,
            )
        }) else {
            return false;
        };
        for member in [id, target] {
            if let Some(view) = self.views.iter_mut().find(|view| view.id == member) {
                view.group = Some(group);
                view.stack_weight = weights.0;
                view.grid_weight = weights.1;
                view.column_weight = weights.2;
                view.column = weights.3;
                view.column_width = weights.4;
            }
        }
        if let Some(record) = self.workspace_mut(workspace) {
            record.tiled_order.retain(|candidate| *candidate != id);
            if let Some(index) = record
                .tiled_order
                .iter()
                .position(|candidate| *candidate == target)
            {
                record.tiled_order.insert(index + 1, id);
            }
        }
        self.retile_workspace(workspace);
        true
    }

    pub(crate) fn tab_step(&self, member: ViewId, direction: CycleDirection) -> Option<ViewId> {
        let projection = self.tiled_projection(self.workspace_for_view(member)?);
        let slot = projection
            .slots
            .iter()
            .find(|slot| slot.group.is_some() && slot.members.contains(&member))?;
        let index = slot
            .members
            .iter()
            .position(|member| *member == slot.view)?;
        let next = match direction {
            CycleDirection::Next => (index + 1) % slot.members.len(),
            CycleDirection::Previous => (index + slot.members.len() - 1) % slot.members.len(),
        };
        slot.members.get(next).copied()
    }

    pub(crate) fn tab_target(&self, selection: TabSelection) -> Option<ViewId> {
        let id = self.group_action_view("tab")?;
        let bar = self.tiled_projection(self.workspace_for_view(id)?);
        let slot = bar
            .slots
            .iter()
            .find(|slot| slot.members.contains(&id) && slot.group.is_some())?;
        let index = slot.members.iter().position(|member| *member == id)?;
        let next = match selection {
            TabSelection::Index(index) => usize::from(index).checked_sub(1)?,
            TabSelection::Cycle(CycleDirection::Next) => (index + 1) % slot.members.len(),
            TabSelection::Cycle(CycleDirection::Previous) => {
                (index + slot.members.len() - 1) % slot.members.len()
            }
        };
        slot.members.get(next).copied()
    }

    pub(crate) fn tab_move(&mut self, direction: CycleDirection) -> bool {
        let Some(id) = self.group_action_view("tab_move") else {
            return false;
        };
        let Some(target) = self
            .tab_target(TabSelection::Cycle(direction))
            .filter(|target| *target != id)
        else {
            tracing::debug!(reason = "no other tab", "group action refused");
            return false;
        };
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        if let Some(record) = self.workspace_mut(workspace) {
            let Some(first) = record.tiled_order.iter().position(|member| *member == id) else {
                return false;
            };
            let Some(second) = record
                .tiled_order
                .iter()
                .position(|member| *member == target)
            else {
                return false;
            };
            record.tiled_order.swap(first, second);
        }
        self.retile_workspace(workspace);
        true
    }
}

#[cfg(test)]
mod tests;
