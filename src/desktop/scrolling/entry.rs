//! where a window joins a strip

use super::order;
use crate::desktop::{DesktopState, WorkspaceRef};
use crate::layout::LayoutKind;

impl DesktopState {
    /// tiled order index a window joining a scrolling workspace takes
    pub(in crate::desktop) fn scrolling_insertion_index(
        &self,
        workspace_id: WorkspaceRef,
    ) -> Option<usize> {
        let workspace = self.workspace(workspace_id)?;
        if workspace.layout != LayoutKind::Scrolling {
            return None;
        }
        let focused = workspace
            .focused
            .filter(|id| {
                workspace.tiled_order.contains(id) && self.is_normal_tiled_participant(*id)
            })
            .or_else(|| {
                self.most_recent(
                    workspace
                        .tiled_order
                        .iter()
                        .copied()
                        .filter(|id| self.is_normal_tiled_participant(*id)),
                )
            });
        let Some(focused) = focused else {
            return Some(workspace.tiled_order.len());
        };
        let position = workspace.tiled_order.iter().position(|id| *id == focused)?;
        let entries = self.order_entries(&workspace.tiled_order);
        let end = order::runs(&entries)
            .into_iter()
            .find(|run| run.members.contains(&position))
            .map_or(position, |run| run.end);
        Some(end.saturating_add(1))
    }
}
