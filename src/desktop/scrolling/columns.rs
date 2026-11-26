//! a workspaces columns

use std::collections::HashMap;

use sweets_config::{ColumnWidth, ScrollingConfig};

use super::{ColumnId, ColumnWidthState};
use crate::desktop::{
    DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceRecord, WorkspaceRef,
    order,
};
use crate::layout::{
    LayoutKind, LayoutRect, Strip, StripAxes, StripColumn, StripMember, StripWidth, WidthBounds,
};

#[derive(Clone, Copy)]
pub(crate) struct ScrollingPosition {
    pub(crate) column: usize,
    pub(crate) row: usize,
}

/// one column of a workspace, found in its tiled order
pub(in crate::desktop) struct ColumnRun {
    pub(in crate::desktop) column: ColumnId,
    pub(in crate::desktop) members: Vec<ViewId>,
    pub(in crate::desktop) start: usize,
    pub(in crate::desktop) end: usize,
}

/// workspaces columns resolved against its lane
pub(super) struct ResolvedStrip {
    pub(super) strip: Strip,
    pub(super) scrolling: ScrollingConfig,
    pub(super) columns: Vec<ColumnId>,
    pub(super) membership: Vec<(ViewId, usize)>,
}

impl DesktopState {
    pub(super) fn resolve_strip(
        &mut self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
    ) -> Option<ResolvedStrip> {
        let runs = self.column_runs(workspace_id);
        let columns = runs.iter().map(|run| run.column).collect::<Vec<_>>();
        let membership = runs
            .iter()
            .enumerate()
            .flat_map(|(index, run)| run.members.iter().map(move |id| (*id, index)))
            .collect::<Vec<_>>();
        let direction = self.strip_direction(workspace_id);
        let axes = StripAxes::new(direction);
        let scrolling = self.scrolling_for(workspace_id);
        let strip_columns = runs
            .iter()
            .map(|run| self.strip_column(&run.members, axes, scrolling.column_width()))
            .collect::<Vec<_>>();
        let strip = Strip::new(
            bounds,
            self.gaps_for_workspace(workspace_id),
            &strip_columns,
            scrolling,
            direction,
        )?;
        Some(ResolvedStrip {
            strip,
            scrolling,
            columns,
            membership,
        })
    }

    fn strip_column(
        &self,
        members: &[ViewId],
        axes: StripAxes,
        default: ColumnWidth,
    ) -> StripColumn {
        let width = members
            .first()
            .and_then(|id| self.view(*id))
            .map_or(StripWidth::Configured(default), |view| {
                view.column_width.strip_width(default)
            });
        let mut bounds = WidthBounds::NONE;
        let members = members
            .iter()
            .map(|id| {
                let hints = self.effective_size_hints(*id);
                let frame = self.border_width(*id).saturating_mul(2);
                let outer = |size: i32| (size > 0).then(|| size.saturating_add(frame));
                if let Some(minimum) = hints.minimum.and_then(|size| outer(axes.along_size(size))) {
                    bounds.minimum = bounds.minimum.max(minimum);
                }
                if let Some(maximum) = hints.maximum.and_then(|size| outer(axes.along_size(size))) {
                    bounds.maximum = Some(bounds.maximum.map_or(maximum, |m| m.min(maximum)));
                }
                StripMember {
                    weight: self.view(*id).map_or(0, |view| view.column_weight),
                    minimum_height: hints
                        .minimum
                        .and_then(|size| outer(axes.across_size(size)))
                        .unwrap_or(frame.saturating_add(1)),
                }
            })
            .collect();
        StripColumn {
            width,
            bounds,
            members,
        }
    }

    /// workspaces columns in order, giving an id to any that needs one
    pub(in crate::desktop) fn column_runs(&mut self, workspace_id: WorkspaceRef) -> Vec<ColumnRun> {
        let Some(order) = self
            .workspace(workspace_id)
            .map(|workspace| workspace.tiled_order.clone())
        else {
            return Vec::new();
        };
        self.raw_column_runs(&order)
            .into_iter()
            .map(|run| {
                let column = run.id.unwrap_or_else(|| self.next_column());
                let members = run
                    .members
                    .iter()
                    .filter_map(|index| order.get(*index).copied())
                    .collect::<Vec<_>>();
                for member in &members {
                    if let Some(view) = self.views.iter_mut().find(|view| view.id == *member) {
                        view.column = Some(column);
                    }
                }
                // a column takes its first member's width, whoever joined it
                if let Some(width) = members
                    .first()
                    .and_then(|id| self.view(*id))
                    .map(|view| view.column_width)
                {
                    self.write_column_width(column, width);
                }
                ColumnRun {
                    column,
                    members,
                    start: run.start,
                    end: run.end,
                }
            })
            .collect()
    }

    pub(crate) fn scrolling_position(&self, id: ViewId) -> Option<ScrollingPosition> {
        let workspace = self.workspace(self.workspace_for_view(id)?)?;
        self.workspace_scrolling_positions(workspace)
            .into_iter()
            .find_map(|(view, position)| (view == id).then_some(position))
    }

    pub(crate) fn scrolling_positions(&self) -> HashMap<ViewId, ScrollingPosition> {
        self.workspaces
            .iter()
            .chain(self.specials.iter().map(|special| &special.workspace))
            .flat_map(|workspace| self.workspace_scrolling_positions(workspace))
            .collect()
    }

    fn workspace_scrolling_positions(
        &self,
        workspace: &WorkspaceRecord,
    ) -> Vec<(ViewId, ScrollingPosition)> {
        if workspace.layout != LayoutKind::Scrolling
            || workspace.tiled_order.is_empty()
            || self.cover_for_workspace(workspace.id).is_some()
        {
            return Vec::new();
        }
        let order = &workspace.tiled_order;
        let entries = self.order_entries(order);
        let mut positions = Vec::new();
        for (column, run) in order::runs(&entries).into_iter().enumerate() {
            let mut row = 0;
            let mut previous_group = None;
            for (&id, entry) in order[run.start..=run.end]
                .iter()
                .zip(&entries[run.start..=run.end])
            {
                if !entry.participates && (run.id.is_none() || entry.id != run.id) {
                    continue;
                }
                let Some(view) = self.view(id).filter(|view| {
                    view.lifecycle == ViewLifecycle::Mapped
                        && view.closing.is_none()
                        && view.mode == ViewMode::Tiled
                        && view.presentation == ViewPresentation::Normal
                        && if view.minimized {
                            self.special_allows_view(id) && self.special_parent_is_shown(id)
                        } else {
                            self.participates_in_tiled_layout(id)
                        }
                }) else {
                    continue;
                };
                if view.group.is_none() || view.group != previous_group {
                    row += 1;
                }
                previous_group = view.group;
                positions.push((
                    id,
                    ScrollingPosition {
                        column: column + 1,
                        row,
                    },
                ));
            }
        }
        positions
    }

    pub(super) fn raw_column_runs(&self, order: &[ViewId]) -> Vec<order::Run<ColumnId>> {
        order::runs(&self.order_entries(order))
    }

    pub(super) fn order_entries(&self, order: &[ViewId]) -> Vec<order::Entry<ColumnId>> {
        let projection = self.project_tiled_order(order, None, None);
        let mut slots = projection.slots.iter().peekable();
        order
            .iter()
            .map(|id| {
                let participates = slots.peek().is_some_and(|slot| slot.view == *id);
                if participates {
                    slots.next();
                }
                order::Entry {
                    id: self.view(*id).and_then(|view| view.column),
                    participates,
                }
            })
            .collect()
    }

    /// width state of every view of `column`, dormant members included
    pub(super) fn write_column_width(&mut self, column: ColumnId, width: ColumnWidthState) {
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.column == Some(column))
        {
            view.column_width = width;
        }
    }

    pub(in crate::desktop) fn next_column(&mut self) -> ColumnId {
        let id = ColumnId(self.next_column_id);
        self.next_column_id = self.next_column_id.saturating_add(1);
        id
    }
}
