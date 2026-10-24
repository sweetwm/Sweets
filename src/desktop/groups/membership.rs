//! read-only logical membership, independent of the held visual presentation

use std::collections::HashMap;

use super::{DesktopState, GroupId, ViewId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GroupMembership {
    pub(crate) id: GroupId,
    pub(crate) index: usize,
    pub(crate) shown: bool,
    pub(crate) locked: bool,
}

impl GroupId {
    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

impl DesktopState {
    pub(crate) fn group_membership(&self, id: ViewId) -> Option<GroupMembership> {
        let group = self.view(id)?.group?;
        let run = self.group_order(id)?;
        Some(GroupMembership {
            id: group,
            locked: self.group_locked(group),
            index: run.iter().position(|member| *member == id)?,
            shown: self.shown_in_group(run) == Some(id),
        })
    }

    /// derive each raw run once per observation, keep no membership cache
    pub(crate) fn group_memberships(&self) -> HashMap<ViewId, GroupMembership> {
        let mut groups = HashMap::new();
        for workspace in self
            .workspaces
            .iter()
            .chain(self.specials.iter().map(|special| &special.workspace))
        {
            let mut remaining = workspace.tiled_order.as_slice();
            while let Some(first) = remaining.first() {
                let Some(group) = self.view(*first).and_then(|view| view.group) else {
                    remaining = &remaining[1..];
                    continue;
                };
                let count = remaining
                    .iter()
                    .take_while(|id| {
                        self.view(**id)
                            .is_some_and(|view| view.group == Some(group))
                    })
                    .count();
                let (run, rest) = remaining.split_at(count);
                let shown = self.shown_in_group(run);
                groups.extend(run.iter().enumerate().map(|(index, member)| {
                    (
                        *member,
                        GroupMembership {
                            id: group,
                            locked: self.group_locked(group),
                            index,
                            shown: shown == Some(*member),
                        },
                    )
                }));
                remaining = rest;
            }
        }
        groups
    }

    fn shown_in_group(&self, run: &[ViewId]) -> Option<ViewId> {
        if let Some(visual) = self
            .tiled_move_visual
            .filter(|visual| run.contains(&visual.view_id))
        {
            return Some(visual.view_id);
        }
        self.shown_in(
            run.iter()
                .copied()
                .filter(|id| self.participates_in_tiled_layout(*id)),
        )
    }
}
