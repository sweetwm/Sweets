use super::{DEFAULT_STACK_WEIGHT, GridRowResize, ResizeAxis, StackResize, ViewWeight};
use crate::desktop::{DesktopState, ResizeEdge, ViewId};
use crate::layout::grid_dimensions;

impl DesktopState {
    pub(super) fn grid_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        edges: ResizeEdge,
    ) -> (Option<StackResize>, Option<GridRowResize>) {
        let (columns, rows) = grid_dimensions(tiled.len());
        if columns == 0 || rows == 0 {
            return (None, None);
        }
        let row = position / columns;
        let column = position % columns;
        let row_first = row.saturating_mul(columns);
        let row_count = tiled.len().saturating_sub(row_first).min(columns);

        let column_resize = if edges.left && column > 0 {
            self.grid_column_resize(tiled, position, position - 1, row_first, row_count, true)
        } else if edges.right && column + 1 < row_count {
            self.grid_column_resize(tiled, position, position + 1, row_first, row_count, false)
        } else {
            None
        };

        let row_resize = if edges.top && row > 0 {
            self.grid_row_resize(tiled, row, row - 1, columns, rows, true)
        } else if edges.bottom && row + 1 < rows {
            self.grid_row_resize(tiled, row, row + 1, columns, rows, false)
        } else {
            None
        };
        (column_resize, row_resize)
    }

    fn grid_column_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        neighbor_position: usize,
        row_first: usize,
        row_count: usize,
        invert_delta: bool,
    ) -> Option<StackResize> {
        let view = self.view(*tiled.get(position)?)?;
        let neighbor = self.view(*tiled.get(neighbor_position)?)?;
        let row = tiled.get(row_first..row_first.saturating_add(row_count))?;
        let total_weight = row
            .iter()
            .filter_map(|id| self.view(*id))
            .fold(0_u32, |total, view| total.saturating_add(view.grid_weight))
            .max(1);
        let span = row
            .iter()
            .filter_map(|id| self.resize_slot(*id))
            .fold(0_i32, |total, target| total.saturating_add(target.size.0))
            .max(1);
        Some(StackResize {
            neighbor: neighbor.id,
            start_self: view.grid_weight,
            start_neighbor: neighbor.grid_weight,
            total_weight,
            span,
            axis: ResizeAxis::Horizontal,
            invert_delta,
            weight: ViewWeight::Grid,
        })
    }

    fn grid_row_resize(
        &self,
        tiled: &[ViewId],
        row: usize,
        neighbor_row: usize,
        columns: usize,
        rows: usize,
        invert_delta: bool,
    ) -> Option<GridRowResize> {
        let workspace = self
            .workspace_for_view(*tiled.first()?)
            .and_then(|id| self.workspace(id))?;
        let weight = |index: usize| {
            workspace
                .grid_row_weights
                .get(index)
                .copied()
                .unwrap_or(DEFAULT_STACK_WEIGHT)
        };
        let total_weight = (0..rows)
            .fold(0_u32, |total, index| total.saturating_add(weight(index)))
            .max(1);
        let span = (0..rows)
            .filter_map(|index| tiled.get(index.saturating_mul(columns)))
            .filter_map(|id| self.resize_slot(*id))
            .fold(0_i32, |total, target| total.saturating_add(target.size.1))
            .max(1);
        Some(GridRowResize {
            row,
            neighbor_row,
            start_self: weight(row),
            start_neighbor: weight(neighbor_row),
            total_weight,
            span,
            invert_delta,
        })
    }
}
