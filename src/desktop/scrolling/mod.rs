//! scrolling-layout

use tracing::debug;

use super::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{LayoutKind, LayoutRect, Strip, StripColumn};

/// identity of one scrolling column. Never reused!
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ColumnId(u64);

/// where scrolling workspaces viewport is
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScrollCamera {
    anchor: ColumnId,
    offset: i32,
    viewport: i32,
}

/// one column of a workspace, found in its tiled order
pub(super) struct ColumnRun {
    pub(super) column: ColumnId,
    pub(super) members: Vec<ViewId>,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// workspaces columns resolved against its lane
struct ResolvedStrip {
    strip: Strip,
    columns: Vec<ColumnId>,
    /// column index of each participating tiled view, in tiled order
    membership: Vec<(ViewId, usize)>,
}

impl DesktopState {
    pub(crate) fn replace_scrolling(&mut self, config: sweets_config::ScrollingConfig) -> bool {
        if self.scrolling == config {
            return false;
        }
        self.scrolling = config;
        let scrolling = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .chain(self.special_refs())
            .filter(|id| {
                self.workspace(*id)
                    .is_some_and(|workspace| workspace.layout == LayoutKind::Scrolling)
            })
            .collect::<Vec<_>>();
        for workspace in &scrolling {
            self.retile_workspace(*workspace);
        }
        !scrolling.is_empty()
    }

    pub(super) fn scrolling_slots(
        &mut self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
    ) -> Vec<LayoutRect> {
        let Some(resolved) = self.resolve_strip(workspace_id, bounds) else {
            if let Some(workspace) = self.workspace_mut(workspace_id) {
                workspace.scroll_camera = None;
            }
            return Vec::new();
        };
        let viewport = self.current_viewport(workspace_id, &resolved);
        self.store_camera(workspace_id, &resolved, viewport, None);
        resolved.strip.slots(viewport)
    }

    /// scrolls id's workspace so its column is shown whole
    pub(crate) fn reveal_view(&mut self, id: ViewId) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        let workspace_id = view.workspace;
        let Some(workspace) = self.workspace(workspace_id) else {
            return false;
        };
        if workspace.layout != LayoutKind::Scrolling || !self.is_normal_tiled_participant(id) {
            return false;
        }
        let Some(bounds) = workspace.last_bounds else {
            debug!(
                view = id.number(),
                "scrolling reveal skipped: the workspace has no bounds"
            );
            return false;
        };
        let Some(resolved) = self.resolve_strip(workspace_id, bounds) else {
            return false;
        };
        let Some(column) = resolved
            .membership
            .iter()
            .find_map(|(member, column)| (*member == id).then_some(*column))
        else {
            return false;
        };
        let current = self.current_viewport(workspace_id, &resolved);
        let revealed = resolved
            .strip
            .place(resolved.strip.reveal_fit(current, column));
        self.store_camera(workspace_id, &resolved, revealed, Some(column));
        self.retile_workspace(workspace_id);
        revealed != current
    }

    /// focuses id and scrolls its column into view
    pub(super) fn focus_and_reveal(&mut self, id: ViewId) -> bool {
        let focused = self.focus(id);
        self.reveal_view(id) || focused
    }

    /// tiled order index a newly mapped window takes on a scrolling workspace
    pub(super) fn scrolling_insertion_index(&self, workspace_id: WorkspaceRef) -> Option<usize> {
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

    pub(crate) fn presentation_is_output_confined(&self, id: ViewId) -> bool {
        self.is_normal_tiled_participant(id)
            && self
                .view(id)
                .and_then(|view| self.workspace(view.workspace))
                .is_some_and(|workspace| workspace.layout == LayoutKind::Scrolling)
    }

    pub(crate) fn output_meets(&self, output_name: &str, geometry: LayoutRect) -> bool {
        self.output_bounds(output_name)
            .is_some_and(|bounds| intersects(geometry, bounds))
    }

    pub(super) fn scrolling_slot_is_shown(&self, id: ViewId) -> bool {
        let Some(view) = self.view(id) else {
            return false;
        };
        let (Some(target), Some(output)) =
            (view.target, self.full_bounds_for_workspace(view.workspace))
        else {
            return false;
        };
        intersects(target, output)
    }

    /// where window about to map onto a scrolling workspace
    pub(super) fn scrolling_initial_target(
        &self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
        mapped: usize,
    ) -> Option<LayoutRect> {
        let columns = vec![
            StripColumn {
                members: 1,
                width: self.scrolling.column_width(),
            };
            mapped.saturating_add(1)
        ];
        let strip = Strip::new(
            bounds,
            self.gaps_for_workspace(workspace_id),
            &columns,
            self.scrolling,
        )?;
        let index = self
            .scrolling_insertion_index(workspace_id)
            .unwrap_or(mapped)
            .min(mapped);
        strip.slots(strip.place(0)).get(index).copied()
    }

    fn resolve_strip(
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
        let width = self.scrolling.column_width();
        let strip_columns = runs
            .iter()
            .map(|run| StripColumn {
                members: run.members.len(),
                width,
            })
            .collect::<Vec<_>>();
        let strip = Strip::new(
            bounds,
            self.gaps_for_workspace(workspace_id),
            &strip_columns,
            self.scrolling,
        )?;
        Some(ResolvedStrip {
            strip,
            columns,
            membership,
        })
    }

    /// workspaces columns in order, giving an id to any that needs one
    pub(super) fn column_runs(&mut self, workspace_id: WorkspaceRef) -> Vec<ColumnRun> {
        let Some(order) = self
            .workspace(workspace_id)
            .map(|workspace| workspace.tiled_order.clone())
        else {
            return Vec::new();
        };
        let entries = self.order_entries(&order);
        order::runs(&entries)
            .into_iter()
            .map(|run| {
                let column = run.column.unwrap_or_else(|| self.next_column());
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
                ColumnRun {
                    column,
                    members,
                    start: run.start,
                    end: run.end,
                }
            })
            .collect()
    }

    fn order_entries(&self, order: &[ViewId]) -> Vec<order::Entry> {
        order
            .iter()
            .map(|id| order::Entry {
                column: self.view(*id).and_then(|view| view.column),
                participates: self.participates_in_tiled_layout(*id),
            })
            .collect()
    }

    /// viewport the camera asks for, placed under the configured policy
    fn current_viewport(&self, workspace_id: WorkspaceRef, resolved: &ResolvedStrip) -> i32 {
        let camera = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera);
        let requested = match camera {
            Some(camera) => resolved
                .columns
                .iter()
                .position(|column| *column == camera.anchor)
                .and_then(|index| resolved.strip.start(index))
                .map_or(camera.viewport, |start| start.saturating_add(camera.offset)),
            // strip seen for the first time shows its focused column
            None => {
                let focused = self
                    .workspace(workspace_id)
                    .and_then(|workspace| workspace.focused);
                let column = resolved
                    .membership
                    .iter()
                    .find_map(|(member, column)| (Some(*member) == focused).then_some(*column))
                    .unwrap_or(0);
                resolved.strip.reveal_fit(0, column)
            }
        };
        resolved.strip.place(requested)
    }

    fn store_camera(
        &mut self,
        workspace_id: WorkspaceRef,
        resolved: &ResolvedStrip,
        viewport: i32,
        anchor: Option<usize>,
    ) {
        let previous = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera);
        let anchor = anchor
            .or_else(|| {
                previous.and_then(|camera| {
                    resolved
                        .columns
                        .iter()
                        .position(|column| *column == camera.anchor)
                })
            })
            .unwrap_or_else(|| resolved.strip.column_at(viewport));
        let (Some(column), Some(start)) = (
            resolved.columns.get(anchor).copied(),
            resolved.strip.start(anchor),
        ) else {
            return;
        };
        if let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.scroll_camera = Some(ScrollCamera {
                anchor: column,
                offset: viewport.saturating_sub(start),
                viewport,
            });
        }
    }

    fn next_column(&mut self) -> ColumnId {
        let id = ColumnId(self.next_column_id);
        self.next_column_id = self.next_column_id.saturating_add(1);
        id
    }
}

fn intersects(first: LayoutRect, second: LayoutRect) -> bool {
    let (ax, ay) = first.location;
    let (bx, by) = second.location;
    i64::from(ax) < i64::from(bx) + i64::from(second.size.0)
        && i64::from(bx) < i64::from(ax) + i64::from(first.size.0)
        && i64::from(ay) < i64::from(by) + i64::from(second.size.1)
        && i64::from(by) < i64::from(ay) + i64::from(first.size.1)
        && first.size.0 > 0
        && first.size.1 > 0
}

mod actions;
mod order;

pub(super) use actions::StripStep;
pub(crate) use actions::{ColumnEdge, ColumnSide};

#[cfg(test)]
mod tests;
