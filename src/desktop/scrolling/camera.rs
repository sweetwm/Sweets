//! scrolling workspaces viewport

use sweets_config::{ColumnWidth, NarrowStrip, ScrollingConfig, ScrollingFocus, SingleColumn};
use tracing::debug;

use super::{ColumnId, ResolvedStrip};
use crate::desktop::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{LayoutKind, LayoutRect};

/// how a reveal places the column it is given
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RevealIntent {
    Policy,
    Center(ColumnCenter),
    PointerEntry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ColumnCenter {
    Focused,
    Visible,
}

/// scrolling workspaces viewport
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) struct ScrollCamera {
    anchor: ColumnId,
    offset: i32,
    viewport: i32,
    bounds: LayoutRect,
    direction: sweets_config::StripDirection,
    placement: (ColumnWidth, SingleColumn, NarrowStrip),
    limits: (i32, i32),
}

impl ScrollCamera {
    pub(in crate::desktop) fn placement_changed(self, scrolling: ScrollingConfig) -> bool {
        self.placement != scrolling.column_placement()
    }

    pub(super) fn pan_gesture(self, workspace: WorkspaceRef) -> super::StripGesture {
        super::StripGesture {
            workspace,
            bounds: self.bounds,
            viewport: self.viewport,
            direction: self.direction,
        }
    }

    pub(super) fn can_pan(self, delta: i32) -> bool {
        self.would_pan_to(self.viewport.saturating_add(delta))
    }

    pub(super) fn would_pan_to(self, requested: i32) -> bool {
        requested.clamp(self.limits.0, self.limits.1) != self.viewport
    }
}

impl DesktopState {
    /// scrolls id's workspace so its column is shown whole
    pub(crate) fn reveal_view(&mut self, id: ViewId) -> bool {
        self.reveal_view_with(id, RevealIntent::Policy)
    }

    /// scrolls id's column into view under `intent`
    pub(crate) fn reveal_view_with(&mut self, id: ViewId, intent: RevealIntent) -> bool {
        // pointer entry is off by default
        if !self.reveal_can_scroll(intent) {
            return false;
        }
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
        let anchor = self.anchor_index(workspace_id, &resolved);
        let requested = match intent {
            RevealIntent::Policy => {
                resolved
                    .strip
                    .reveal(current, column, resolved.scrolling.focus(), anchor)
            }
            RevealIntent::Center(ColumnCenter::Focused) => {
                resolved
                    .strip
                    .reveal(current, column, ScrollingFocus::Center, anchor)
            }
            RevealIntent::Center(ColumnCenter::Visible) => {
                resolved.strip.center_visible(current, column)
            }
            RevealIntent::PointerEntry => {
                let minimum = self.scrolling.follow_min_visible();
                if !shown_enough(&resolved, current, column, minimum) {
                    return false;
                }
                resolved
                    .strip
                    .reveal(current, column, resolved.scrolling.focus(), anchor)
            }
        };
        let revealed = resolved.strip.place(requested);
        if intent == RevealIntent::Center(ColumnCenter::Visible) && revealed == current {
            debug!(
                view = id.number(),
                "visible column centering kept the viewport"
            );
            return false;
        }
        self.store_camera(workspace_id, bounds, &resolved, revealed, Some(column));
        self.retile_workspace(workspace_id);
        revealed != current
    }

    pub(crate) fn reveal_can_scroll(&self, intent: RevealIntent) -> bool {
        intent != RevealIntent::PointerEntry || self.scrolling.follow_min_visible() != 0
    }

    pub(crate) fn visible_columns_focus(&self) -> Option<ViewId> {
        let Some((focused, workspace)) = self
            .focused()
            .and_then(|id| self.workspace_for_view(id).map(|workspace| (id, workspace)))
        else {
            debug!("visible column centering refused: no focused window");
            return None;
        };
        self.column_action_workspace(workspace)?;
        if !self.is_normal_tiled_participant(focused) {
            debug!("visible column centering refused: focus is outside the strip");
            return None;
        }
        Some(focused)
    }

    /// index the stored camera measures the viewport from
    fn anchor_index(&self, workspace_id: WorkspaceRef, resolved: &ResolvedStrip) -> Option<usize> {
        let camera = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera)?;
        resolved
            .columns
            .iter()
            .position(|column| *column == camera.anchor)
    }

    /// viewport the camera asks for, placed under the configured policy
    pub(super) fn current_viewport(
        &self,
        workspace_id: WorkspaceRef,
        resolved: &ResolvedStrip,
    ) -> i32 {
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
                let column = self.focused_column(workspace_id, resolved).unwrap_or(0);
                resolved
                    .strip
                    .reveal(0, column, resolved.scrolling.focus(), None)
            }
        };
        resolved.strip.place(requested)
    }

    /// viewport for a retile: the stored camera, plus a repair reveal of the
    /// focused column when the lane or its placement settings changed
    pub(super) fn retile_viewport(
        &self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
        resolved: &ResolvedStrip,
    ) -> (i32, Option<usize>) {
        let viewport = self.current_viewport(workspace_id, resolved);
        let direction = self.strip_direction(workspace_id);
        let moved = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera)
            // a location alone moves nothing on the strip
            .is_some_and(|camera| {
                camera.bounds.size != bounds.size
                    || camera.direction != direction
                    || camera.placement_changed(resolved.scrolling)
            });
        let Some(column) = moved
            .then(|| self.focused_column(workspace_id, resolved))
            .flatten()
        else {
            return (viewport, None);
        };
        let anchor = self.anchor_index(workspace_id, resolved);
        let requested = resolved
            .strip
            .reveal(viewport, column, resolved.scrolling.focus(), anchor);
        let repaired = resolved.strip.place(requested);
        debug!(
            column,
            from = viewport,
            to = repaired,
            ?bounds,
            ?direction,
            "scrolling placement changed; focused column repair-revealed"
        );
        (repaired, Some(column))
    }

    fn focused_column(
        &self,
        workspace_id: WorkspaceRef,
        resolved: &ResolvedStrip,
    ) -> Option<usize> {
        let focused = self.workspace(workspace_id)?.focused?;
        resolved
            .membership
            .iter()
            .find_map(|(member, column)| (*member == focused).then_some(*column))
    }

    pub(super) fn store_camera(
        &mut self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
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
        let direction = self.strip_direction(workspace_id);
        if let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.scroll_camera = Some(ScrollCamera {
                anchor: column,
                offset: viewport.saturating_sub(start),
                viewport,
                bounds,
                direction,
                placement: resolved.scrolling.column_placement(),
                limits: (
                    resolved.strip.place(i32::MIN),
                    resolved.strip.place(i32::MAX),
                ),
            });
        }
    }
}

/// `minimum` basis points of a column already lie inside the viewport
fn shown_enough(resolved: &ResolvedStrip, viewport: i32, column: usize, minimum: u16) -> bool {
    let (Some(start), Some(width)) = (
        resolved.strip.start(column),
        resolved.strip.width(column).filter(|width| *width > 0),
    ) else {
        return false;
    };
    let end = viewport.saturating_add(resolved.strip.span());
    let shown = start
        .saturating_add(width)
        .min(end)
        .saturating_sub(start.max(viewport))
        .max(0);
    i64::from(shown) * i64::from(ColumnWidth::PROPORTION_DENOMINATOR)
        >= i64::from(width) * i64::from(minimum)
}
