//! scrolling workspaces viewport

use sweets_config::{ColumnWidth, ScrollingFocus};
use tracing::debug;

use super::{ColumnId, ResolvedStrip};
use crate::desktop::{DesktopState, ViewId, WorkspaceRef};
use crate::layout::{LayoutKind, LayoutRect, Strip};

/// how a reveal places the column it is given
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RevealIntent {
    /// configured scrolling.focus policy
    Policy,
    /// centred whatever the policy says, for center_window
    Center,
    /// pointer entry, which scrolls only under follow_min_visible
    PointerEntry,
}

/// scrolling workspaces viewport
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) struct ScrollCamera {
    anchor: ColumnId,
    offset: i32,
    viewport: i32,
    /// work area the viewport was placed in
    bounds: LayoutRect,
}

impl DesktopState {
    /// scrolls id's workspace so its column is shown whole
    pub(crate) fn reveal_view(&mut self, id: ViewId) -> bool {
        self.reveal_view_with(id, RevealIntent::Policy)
    }

    /// scrolls id's column into view under `intent`
    pub(crate) fn reveal_view_with(&mut self, id: ViewId, intent: RevealIntent) -> bool {
        // pointer entry is off by default, so a session not using it asks the
        // desktop nothing
        if intent == RevealIntent::PointerEntry && self.scrolling.follow_min_visible() == 0 {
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
                    .reveal(current, column, self.scrolling.focus(), anchor)
            }
            RevealIntent::Center => {
                resolved
                    .strip
                    .reveal(current, column, ScrollingFocus::Center, anchor)
            }
            RevealIntent::PointerEntry => {
                let minimum = self.scrolling.follow_min_visible();
                if !shown_enough(&resolved, current, column, minimum) {
                    return false;
                }
                resolved
                    .strip
                    .reveal(current, column, self.scrolling.focus(), anchor)
            }
        };
        let revealed = resolved.strip.place(requested);
        self.store_camera(workspace_id, bounds, &resolved, revealed, Some(column));
        self.retile_workspace(workspace_id);
        revealed != current
    }

    /// centres the focused window's column whatever "scrolling.focus" says
    pub(crate) fn center_focused_column(&mut self) -> bool {
        let Some(current) = self.focused() else {
            return false;
        };
        if self.is_covering(current) {
            return false;
        }
        self.reveal_view_with(current, RevealIntent::Center)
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
                    .reveal(0, column, self.scrolling.focus(), None)
            }
        };
        resolved.strip.place(requested)
    }

    /// viewport for a retile: the stored camera, plus a repair reveal of the
    /// focused column when the work area moved under it
    pub(super) fn retile_viewport(
        &self,
        workspace_id: WorkspaceRef,
        bounds: LayoutRect,
        resolved: &ResolvedStrip,
    ) -> (i32, Option<usize>) {
        let viewport = self.current_viewport(workspace_id, resolved);
        let moved = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera)
            // a location alone moves nothing on the strip
            .is_some_and(|camera| camera.bounds.size != bounds.size);
        let Some(column) = moved
            .then(|| self.focused_column(workspace_id, resolved))
            .flatten()
        else {
            return (viewport, None);
        };
        let anchor = self.anchor_index(workspace_id, resolved);
        let requested = resolved
            .strip
            .reveal(viewport, column, self.scrolling.focus(), anchor);
        let repaired = resolved.strip.place(requested);
        debug!(
            column,
            from = viewport,
            to = repaired,
            ?bounds,
            "scrolling work area changed; focused column repair-revealed"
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

    /// viewport the stored camera gives a strip that gained a column
    pub(super) fn prospective_viewport(
        &self,
        workspace_id: WorkspaceRef,
        columns: &[Option<ColumnId>],
        strip: &Strip,
    ) -> i32 {
        let camera = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.scroll_camera);
        let requested = camera.map_or(0, |camera| {
            columns
                .iter()
                .position(|column| *column == Some(camera.anchor))
                .and_then(|index| strip.start(index))
                .map_or(camera.viewport, |start| start.saturating_add(camera.offset))
        });
        strip.place(requested)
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
        if let Some(workspace) = self.workspace_mut(workspace_id) {
            workspace.scroll_camera = Some(ScrollCamera {
                anchor: column,
                offset: viewport.saturating_sub(start),
                viewport,
                bounds,
            });
        }
    }
}

/// whether `minimum` basis points of a column already lie inside the viewport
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
