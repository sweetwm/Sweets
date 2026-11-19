//! scrolling-layout

use sweets_config::ColumnWidth;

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

/// immutable start point of direct strip manipulation
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StripGesture {
    workspace: WorkspaceRef,
    bounds: LayoutRect,
    viewport: i32,
    direction: sweets_config::StripDirection,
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

impl DesktopState {
    pub(crate) fn begin_strip_gesture(&mut self, output_name: &str) -> Option<StripGesture> {
        let workspace = self
            .outputs
            .iter()
            .find(|output| output.name == output_name)?
            .workspace?;
        let workspace = WorkspaceRef::Numbered(workspace);
        let record = self.workspace(workspace)?;
        if record.layout != LayoutKind::Scrolling {
            return None;
        }
        let bounds = record.last_bounds?;
        let resolved = self.resolve_strip(workspace, bounds)?;
        Some(StripGesture {
            workspace,
            bounds,
            viewport: self.current_viewport(workspace, &resolved),
            direction: self.strip_direction(workspace),
        })
    }

    pub(crate) fn update_strip_gesture(
        &mut self,
        gesture: StripGesture,
        displacement: f64,
    ) -> bool {
        if !displacement.is_finite() {
            return false;
        }
        let requested = gesture.viewport.saturating_add(
            displacement
                .round()
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
        );
        self.pan_strip_to(gesture, |_| requested)
    }

    fn pan_strip_to(
        &mut self,
        gesture: StripGesture,
        requested: impl FnOnce(&Strip) -> i32,
    ) -> bool {
        let Some(record) = self.workspace(gesture.workspace) else {
            return false;
        };
        if record.layout != LayoutKind::Scrolling
            || record.last_bounds != Some(gesture.bounds)
            || self.strip_direction(gesture.workspace) != gesture.direction
        {
            return false;
        }
        let Some(resolved) = self.resolve_strip(gesture.workspace, gesture.bounds) else {
            return false;
        };
        let viewport = resolved.strip.place(requested(&resolved.strip));
        if viewport == self.current_viewport(gesture.workspace, &resolved) {
            return false;
        }
        self.store_camera(gesture.workspace, gesture.bounds, &resolved, viewport, None);
        self.retile_workspace(gesture.workspace);
        true
    }

    pub(crate) fn cancel_strip_gesture(&mut self, gesture: StripGesture) -> bool {
        self.update_strip_gesture(gesture, 0.0)
    }

    pub(crate) fn replace_scrolling(&mut self, config: sweets_config::ScrollingConfig) -> bool {
        if self.scrolling == config {
            return false;
        }
        let replaced = std::mem::replace(&mut self.scrolling, config);
        let ids = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .chain(self.special_refs())
            .collect::<Vec<_>>();
        let mut scrolling = Vec::new();
        for id in ids {
            let Some(workspace) = self.workspace_mut(id) else {
                continue;
            };
            let before = replaced.with_direction(workspace.strip_direction);
            // a cycled direction is a runtime override, like master position
            if !workspace.strip_direction_overridden {
                workspace.strip_direction = config.direction();
            }
            let after = config.with_direction(workspace.strip_direction);
            if workspace.layout == LayoutKind::Scrolling && before.places_differently(after) {
                scrolling.push(id);
            }
        }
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
        let (viewport, anchor) = self.retile_viewport(workspace_id, bounds, &resolved);
        self.store_camera(workspace_id, bounds, &resolved, viewport, anchor);
        resolved.strip.slots(viewport)
    }

    /// focuses id and scrolls its column into view
    pub(super) fn focus_and_reveal(&mut self, id: ViewId) -> bool {
        let focused = self.focus(id);
        self.reveal_view(id) || focused
    }

    pub(crate) fn focused_is_on_a_strip(&self) -> bool {
        self.focused().is_some_and(|id| self.is_on_a_strip(id))
    }

    /// whether the view is a tiled member of a scrolling strip
    pub(crate) fn is_on_a_strip(&self, id: ViewId) -> bool {
        self.is_normal_tiled_participant(id)
            && self
                .view(id)
                .and_then(|view| self.workspace(view.workspace))
                .is_some_and(|workspace| workspace.layout == LayoutKind::Scrolling)
    }

    /// a strip slot may lie past its output, its view is clipped there
    pub(crate) fn presentation_is_output_confined(&self, id: ViewId) -> bool {
        self.is_on_a_strip(id)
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
            self.strip_placement(workspace_id),
        )?;
        strip.slots(strip.place(0)).get(index).copied()
    }

    /// which way the workspace's strip grows
    pub(in crate::desktop) fn strip_direction(
        &self,
        workspace_id: WorkspaceRef,
    ) -> sweets_config::StripDirection {
        self.workspace(workspace_id)
            .map_or(self.scrolling.direction(), |workspace| {
                workspace.strip_direction
            })
    }

    /// the scrolling policy with the workspace's own direction
    fn strip_placement(&self, workspace_id: WorkspaceRef) -> sweets_config::ScrollingConfig {
        self.scrolling
            .with_direction(self.strip_direction(workspace_id))
    }

    /// rotates the workspace's strip direction, which master position cycling
    /// reaches on a scrolling workspace
    pub(in crate::desktop) fn cycle_strip_direction(
        &mut self,
        workspace_id: WorkspaceRef,
        direction: super::CycleDirection,
    ) -> bool {
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        let from = workspace.strip_direction;
        workspace.strip_direction = match direction {
            super::CycleDirection::Next => from.clockwise(),
            super::CycleDirection::Previous => from.counterclockwise(),
        };
        workspace.strip_direction_overridden = true;
        tracing::debug!(
            ?workspace_id,
            ?from,
            to = ?workspace.strip_direction,
            "scrolling direction cycled"
        );
        self.retile_workspace(workspace_id);
        true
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
mod camera;
mod columns;
mod drop;
mod entry;
mod member;
mod migration;
mod pan;
mod resize;
mod sizing;
mod tabs;

pub(super) use actions::StripStep;
pub(crate) use actions::{ColumnMove, ColumnSide};
pub(super) use camera::ScrollCamera;
pub(crate) use camera::{ColumnCenter, RevealIntent};
use columns::{ColumnRun, ResolvedStrip};
pub(super) use drop::{StripEntry, StripTarget};
pub(crate) use resize::StripResize;
pub(crate) use sizing::ColumnSizing;

#[cfg(test)]
mod tests;
