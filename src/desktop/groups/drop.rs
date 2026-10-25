use super::super::{DesktopState, ViewId};

/// a stable member and the insertion boundary beside it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TabDrop {
    pub(crate) member: ViewId,
    pub(crate) side: TabDropSide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabDropSide {
    Before,
    After,
}

impl DesktopState {
    /// whether this bar accepts a window arriving from another group
    pub(crate) fn accepts_tab_drop(&self, id: ViewId, target: TabDrop) -> bool {
        self.view(target.member)
            .and_then(|view| view.group)
            .is_some_and(|group| {
                self.group_accepts_member(group)
                    && self.view(id).is_some_and(|view| view.group != Some(group))
            })
    }

    /// internal ordering remains available even when admission is locked
    pub(crate) fn can_reorder_tab(&self, id: ViewId, target: TabDrop) -> bool {
        self.group_order(id)
            .is_some_and(|members| members.contains(&target.member))
    }

    /// resolves a tab boundary against the current raw group order
    pub(in crate::desktop) fn tab_drop_index(&self, target: TabDrop) -> Option<usize> {
        self.group_order(target.member)?;
        let view = self.view(target.member)?;
        let index = self
            .workspace(view.workspace)?
            .tiled_order
            .iter()
            .position(|id| *id == target.member)?;
        Some(index + usize::from(target.side == TabDropSide::After))
    }

    /// reorders one member without changing its group, selection or lock
    pub(crate) fn reorder_tab(&mut self, id: ViewId, target: TabDrop) -> bool {
        if !self.can_reorder_tab(id, target) {
            return false;
        }
        let Some(index) = self.tab_drop_index(target) else {
            return false;
        };
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let Some(record) = self.workspace_mut(workspace) else {
            return false;
        };
        let before = record.tiled_order.clone();
        super::super::placement::reorder_drop_members(&mut record.tiled_order, &[id], index);
        if record.tiled_order == before {
            return false;
        }
        self.retile_workspace(workspace);
        true
    }
}
