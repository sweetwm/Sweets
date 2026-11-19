use sweets_config::SingleColumn;
use tracing::debug;

use super::{ColumnId, ColumnWidthState};
use crate::desktop::{
    DesktopState, ResizeEdge, ViewId, WorkspaceRef,
    resize::{DEFAULT_STACK_WEIGHT, resized_weight_pair},
};
use crate::layout::{self, StripAxes, StripEdge};

/// one pointer resize grab on a strip drags
pub(crate) struct StripResize {
    column: ColumnId,
    axes: StripAxes,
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
    above: bool,
}

/// resize edges named by where they lie on a strip
#[derive(Clone, Copy, Debug, Default)]
struct StripSides {
    leading: bool,
    trailing: bool,
    before: bool,
    after: bool,
}

impl StripSides {
    fn from_screen(axes: StripAxes, edge: ResizeEdge) -> Self {
        let (low, high, cross_low, cross_high) = if axes.horizontal() {
            (edge.left, edge.right, edge.top, edge.bottom)
        } else {
            (edge.top, edge.bottom, edge.left, edge.right)
        };
        let (leading, trailing) = if axes.reversed() {
            (high, low)
        } else {
            (low, high)
        };
        Self {
            leading,
            trailing,
            before: cross_low,
            after: cross_high,
        }
    }

    fn to_screen(self, axes: StripAxes) -> ResizeEdge {
        let (low, high) = if axes.reversed() {
            (self.trailing, self.leading)
        } else {
            (self.leading, self.trailing)
        };
        if axes.horizontal() {
            ResizeEdge::new(low, high, self.before, self.after)
        } else {
            ResizeEdge::new(self.before, self.after, low, high)
        }
    }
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
        let axes = resolved.strip.axes();
        let requested = StripSides::from_screen(axes, requested);
        let mut edges = StripSides::default();

        // a lone filling column is always the whole lane, whatever it stores
        let fills =
            resolved.strip.len() == 1 && self.scrolling.single_column() == SingleColumn::Fill;
        let edge = if requested.leading {
            Some(StripEdge::Leading)
        } else if requested.trailing {
            Some(StripEdge::Trailing)
        } else {
            None
        };
        let width = match (edge, resolved.strip.width(column)) {
            (Some(edge), Some(start_width)) if !fills => {
                edges.leading = edge == StripEdge::Leading;
                edges.trailing = edge == StripEdge::Trailing;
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

        let above = requested.before;
        let neighbor = if above {
            position.member.checked_sub(1)
        } else if requested.after {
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
                .fold(0_i32, |total, target| {
                    total.saturating_add(axes.across_size(target.size))
                })
                .max(1);
            edges.before = above;
            edges.after = !above;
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
                ?axes,
                fills,
                "strip resize ignored: no requested edge can be dragged"
            );
            return None;
        }
        Some((
            StripResize {
                column: run.column,
                axes,
                width,
                member,
            },
            edges.to_screen(axes),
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
        if self.strip_axes(workspace) != grab.axes {
            debug!(
                ?workspace,
                "scrolling resize ignored after direction changed"
            );
            return false;
        }
        let (along, across) = grab.axes.delta(delta);
        let mut changed = false;
        if let Some(drag) = &grab.width {
            changed |= self.drag_column_width(workspace, bounds, grab.column, drag, along);
        }
        if let Some(drag) = &grab.member {
            changed |= self.drag_member_height(id, drag, across);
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
