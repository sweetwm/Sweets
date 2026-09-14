//! where a window joins a strip

use super::order;
use crate::desktop::{DesktopState, ViewId, WorkspaceRef, arrange::distance_squared};
use crate::layout::{LayoutKind, Strip};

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

    /// tiled order index whose new column, seen through the stored camera,
    /// lies nearest `point`. Only column boundaries are offered
    pub(in crate::desktop) fn scrolling_prospective_index(
        &self,
        workspace_id: WorkspaceRef,
        entering: ViewId,
        point: (f64, f64),
    ) -> Option<usize> {
        let record = self.workspace(workspace_id)?;
        let bounds = record.last_bounds?;
        let order = record
            .tiled_order
            .iter()
            .copied()
            .filter(|id| *id != entering)
            .collect::<Vec<_>>();
        let runs = order::runs(&self.order_entries(&order));
        if runs.is_empty() {
            return None;
        }
        let columns = runs
            .iter()
            .map(|run| {
                let members = run
                    .members
                    .iter()
                    .filter_map(|index| order.get(*index).copied())
                    .collect::<Vec<_>>();
                self.strip_column(&members)
            })
            .collect::<Vec<_>>();
        let entering_column = self.strip_column(&[entering]);
        let gaps = self.gaps_for_workspace(workspace_id);
        (0..=runs.len())
            .filter_map(|boundary| {
                let mut prospective = columns.clone();
                prospective.insert(boundary, entering_column.clone());
                let mut ids = runs.iter().map(|run| run.column).collect::<Vec<_>>();
                ids.insert(boundary, None);
                let strip = Strip::new(bounds, gaps, &prospective, self.scrolling)?;
                let viewport = self.prospective_viewport(workspace_id, &ids, &strip);
                let before = columns[..boundary]
                    .iter()
                    .map(|column| column.members.len())
                    .sum::<usize>();
                let slot = *strip.slots(viewport).get(before)?;
                let index = runs.get(boundary).map_or(order.len(), |run| run.start);
                Some((distance_squared(slot, point), index))
            })
            .min_by(|(first, _), (second, _)| first.total_cmp(second))
            .map(|(_, index)| index)
    }
}
