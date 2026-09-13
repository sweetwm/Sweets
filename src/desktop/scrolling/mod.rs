//! scrolling-layout

use sweets_config::ColumnWidth;
use tracing::debug;

use super::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{LayoutKind, LayoutRect, Strip, StripColumn, StripWidth};

/// identity of one scrolling column. Never reused!
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ColumnId(u64);

/// width a column asks for, carried the same by every member
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ColumnWidthState {
    width: Option<ColumnWidth>,
    full: bool,
}

impl ColumnWidthState {
    pub(crate) fn explicit(width: ColumnWidth) -> Self {
        Self {
            width: Some(width),
            full: false,
        }
    }

    fn strip_width(self, default: ColumnWidth) -> StripWidth {
        if self.full {
            StripWidth::Full
        } else {
            StripWidth::Configured(self.width.unwrap_or(default))
        }
    }
}

/// where scrolling workspaces viewport is
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScrollCamera {
    anchor: ColumnId,
    offset: i32,
    viewport: i32,
}

impl DesktopState {
    pub(crate) fn replace_scrolling(&mut self, config: sweets_config::ScrollingConfig) -> bool {
        if self.scrolling == config {
            return false;
        }
        let replaced = std::mem::replace(&mut self.scrolling, config);
        if !replaced.places_differently(config) {
            return false;
        }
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
            // a new width moves every column, so keep the focused one in view
            if let Some(focused) = self.workspace(*workspace).and_then(|record| record.focused) {
                self.reveal_view(focused);
            }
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
        width: ColumnWidthState,
    ) -> Option<LayoutRect> {
        let default = self.scrolling.column_width();
        let mut columns = vec![StripColumn::single(default); mapped.saturating_add(1)];
        let index = self
            .scrolling_insertion_index(workspace_id)
            .unwrap_or(mapped)
            .min(mapped);
        if let Some(column) = columns.get_mut(index) {
            column.width = width.strip_width(default);
        }
        let strip = Strip::new(
            bounds,
            self.gaps_for_workspace(workspace_id),
            &columns,
            self.scrolling,
        )?;
        strip.slots(strip.place(0)).get(index).copied()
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
mod columns;
mod order;
mod sizing;

pub(super) use actions::StripStep;
pub(crate) use actions::{ColumnEdge, ColumnSide};
use columns::{ColumnRun, ResolvedStrip};
pub(crate) use sizing::ColumnSizing;

#[cfg(test)]
mod tests;
