use sweets_config::SingleColumn;
use tracing::debug;

use super::{ColumnId, ColumnWidthState};
use crate::desktop::{
    DesktopState, ResizeEdge, ViewId, WorkspaceRef,
    resize::{DEFAULT_STACK_WEIGHT, resized_weight_pair},
};
use crate::layout::{self, StripEdge};

/// one pointer resize grab on a strip drags
pub(crate) struct StripResize {
    column: ColumnId,
    width: Option<WidthDrag>,
    member: Option<MemberDrag>,
}

struct WidthDrag {
    edge: StripEdge,
    start_width: i32,
    start_viewport: i32,
    start_state: ColumnWidthState,
}

struct MemberDrag {
    neighbor: ViewId,
    start_self: u32,
    start_neighbor: u32,
    total_weight: u32,
    span: i32,
    /// the neighbour lies above, dragging up grows this member
    above: bool,
}

impl DesktopState {
    pub(in crate::desktop) fn begin_strip_resize(
        &mut self,
        id: ViewId,
        requested: ResizeEdge,
    ) -> Option<(StripResize, ResizeEdge)> {
        let position = self.strip_position(id)?;
        let workspace = position.workspace;
        let bounds = self.workspace(workspace)?.last_bounds?;
        let resolved = self.resolve_strip(workspace, bounds)?;
        let column = position.column;
        let run = &position.runs[column];
        let mut edges = ResizeEdge::new(false, false, false, false);

        // a lone filling column is always the whole lane, whatever it stores
        let fills =
            resolved.strip.len() == 1 && self.scrolling.single_column() == SingleColumn::Fill;
        let edge = if requested.left {
            Some(StripEdge::Leading)
        } else if requested.right {
            Some(StripEdge::Trailing)
        } else {
            None
        };
        let width = match (edge, resolved.strip.width(column)) {
            (Some(edge), Some(start_width)) if !fills => {
                edges.left = edge == StripEdge::Leading;
                edges.right = edge == StripEdge::Trailing;
                Some(WidthDrag {
                    edge,
                    start_width,
                    start_viewport: self.current_viewport(workspace, &resolved),
                    start_state: self
                        .view(id)
                        .map(|view| view.column_width)
                        .unwrap_or_default(),
                })
            }
            _ => None,
        };

        let above = requested.top;
        let neighbor = if above {
            position.member.checked_sub(1)
        } else if requested.bottom {
            Some(position.member + 1)
        } else {
            None
        }
        .and_then(|index| run.members.get(index))
        .copied();
        let member = neighbor.map(|neighbor| {
            let weight = |id: ViewId| {
                self.view(id)
                    .map_or(DEFAULT_STACK_WEIGHT, |view| view.column_weight)
            };
            let total_weight = run
                .members
                .iter()
                .fold(0_u32, |total, id| total.saturating_add(weight(*id)))
                .max(1);
            let span = run
                .members
                .iter()
                .filter_map(|id| self.target(*id))
                .fold(0_i32, |total, target| total.saturating_add(target.size.1))
                .max(1);
            edges.top = above;
            edges.bottom = !above;
            MemberDrag {
                neighbor,
                start_self: weight(id),
                start_neighbor: weight(neighbor),
                total_weight,
                span,
                above,
            }
        });

        if width.is_none() && member.is_none() {
            debug!(
                view = id.number(),
                ?requested,
                fills,
                "strip resize ignored: no requested edge can be dragged"
            );
            return None;
        }
        Some((
            StripResize {
                column: run.column,
                width,
                member,
            },
            edges,
        ))
    }

    pub(in crate::desktop) fn update_strip_resize(
        &mut self,
        id: ViewId,
        workspace: WorkspaceRef,
        grab: &StripResize,
        delta: (i32, i32),
    ) -> bool {
        let Some(bounds) = self
            .workspace(workspace)
            .and_then(|record| record.last_bounds)
        else {
            return false;
        };
        let mut changed = false;
        if let Some(drag) = &grab.width {
            changed |= self.drag_column_width(workspace, bounds, grab.column, drag, delta.0);
        }
        if let Some(drag) = &grab.member {
            changed |= self.drag_member_height(id, drag, delta.1);
        }
        if changed {
            self.retile_workspace(workspace);
        }
        changed
    }

    fn drag_column_width(
        &mut self,
        workspace: WorkspaceRef,
        bounds: layout::LayoutRect,
        column: ColumnId,
        drag: &WidthDrag,
        delta: i32,
    ) -> bool {
        let Some(resolved) = self.resolve_strip(workspace, bounds) else {
            return false;
        };
        let Some(index) = resolved.columns.iter().position(|id| *id == column) else {
            return false;
        };
        let Some(width) = layout::dragged_width(
            &resolved.strip,
            index,
            drag.edge,
            drag.start_width,
            drag.start_viewport,
            delta,
        ) else {
            return false;
        };
        let state = if width == drag.start_width {
            drag.start_state
        } else {
            self.explicit_width(drag.start_state, width, &resolved.strip)
        };
        let current = self
            .views
            .iter()
            .find(|view| view.column == Some(column))
            .map(|view| view.column_width);
        if current == Some(state) {
            return false;
        }
        self.write_column_width(column, state);
        // stored width may round, camera follows what it resolves to
        let Some(resolved) = self.resolve_strip(workspace, bounds) else {
            return true;
        };
        let actual = resolved.strip.width(index).unwrap_or(width);
        let viewport =
            layout::compensated_viewport(drag.edge, drag.start_viewport, drag.start_width, actual);
        let placed = resolved.strip.place(viewport);
        self.store_camera(workspace, bounds, &resolved, placed, Some(index));
        true
    }

    fn drag_member_height(&mut self, id: ViewId, drag: &MemberDrag, delta: i32) -> bool {
        let (own, neighbor) = resized_weight_pair(
            drag.start_self,
            drag.start_neighbor,
            drag.total_weight,
            drag.span,
            delta,
            drag.above,
        );
        let weight = |desktop: &Self, id: ViewId| desktop.view(id).map(|view| view.column_weight);
        if weight(self, id) == Some(own) && weight(self, drag.neighbor) == Some(neighbor) {
            return false;
        }
        for view in &mut self.views {
            if view.id == id {
                view.column_weight = own;
            } else if view.id == drag.neighbor {
                view.column_weight = neighbor;
            }
        }
        true
    }
}
