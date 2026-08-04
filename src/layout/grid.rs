use super::{
    LayoutGaps, LayoutRect, MasterPosition, MasterRatio,
    master_stack::{bounded_inner_gap, effective_outer_gap, weighted_sizes},
};

const DEFAULT_WEIGHT: u32 = 1_000;

pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    arrange_weighted(
        bounds,
        view_count,
        master_ratio,
        master_position,
        gaps,
        &[],
        &[],
    )
}

pub(crate) fn arrange_weighted(
    bounds: LayoutRect,
    view_count: usize,
    _master_ratio: MasterRatio,
    _master_position: MasterPosition,
    gaps: LayoutGaps,
    column_weights: &[u32],
    row_weights: &[u32],
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }

    let outer = effective_outer_gap(gaps, view_count, width, height);
    let tiled_bounds = LayoutRect::new(
        (
            bounds.location.0.saturating_add(outer),
            bounds.location.1.saturating_add(outer),
        ),
        (
            width.saturating_sub(outer.saturating_mul(2)),
            height.saturating_sub(outer.saturating_mul(2)),
        ),
    );
    let (columns, rows) = dimensions(view_count);
    let row_gap = bounded_inner_gap(tiled_bounds.size.1, rows, gaps.inner);
    let row_span = i64::from(tiled_bounds.size.1).saturating_sub(
        i64::from(row_gap)
            .saturating_mul(i64::try_from(rows.saturating_sub(1)).unwrap_or(i64::MAX)),
    );
    let normalized_row_weights = normalized_weights(row_weights, 0, rows);
    let row_sizes = weighted_sizes(row_span, rows, &normalized_row_weights);
    let mut row_y = tiled_bounds.location.1;
    let mut tiles = Vec::with_capacity(view_count);

    for (row, row_height) in row_sizes.into_iter().enumerate() {
        let first = row.saturating_mul(columns);
        let row_count = view_count.saturating_sub(first).min(columns);
        let column_gap = bounded_inner_gap(tiled_bounds.size.0, row_count, gaps.inner);
        let column_span =
            i64::from(tiled_bounds.size.0)
                .saturating_sub(i64::from(column_gap).saturating_mul(
                    i64::try_from(row_count.saturating_sub(1)).unwrap_or(i64::MAX),
                ));
        let normalized_column_weights = normalized_weights(column_weights, first, row_count);
        let column_sizes = weighted_sizes(column_span, row_count, &normalized_column_weights);
        let mut column_x = tiled_bounds.location.0;

        for column_width in column_sizes {
            tiles.push(LayoutRect::new(
                (column_x, row_y),
                (column_width, row_height),
            ));
            column_x = column_x
                .saturating_add(column_width)
                .saturating_add(column_gap);
        }
        row_y = row_y.saturating_add(row_height).saturating_add(row_gap);
    }

    tiles
}

fn normalized_weights(weights: &[u32], first: usize, count: usize) -> Vec<u32> {
    if weights.is_empty() {
        return Vec::new();
    }
    (first..first.saturating_add(count))
        .map(|index| weights.get(index).copied().unwrap_or(DEFAULT_WEIGHT))
        .collect()
}

pub(crate) fn dimensions(view_count: usize) -> (usize, usize) {
    if view_count == 0 {
        return (0, 0);
    }
    let mut columns = 1_usize;
    while columns.saturating_mul(columns) < view_count {
        columns = columns.saturating_add(1);
    }
    (columns, view_count.div_ceil(columns))
}
