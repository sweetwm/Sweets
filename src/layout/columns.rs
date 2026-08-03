use super::{
    LayoutGaps, LayoutRect, MasterPosition, MasterRatio,
    master_stack::{bounded_inner_gap, effective_outer_gap, oriented_rect, weighted_sizes},
};

pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    arrange_weighted(bounds, view_count, master_ratio, master_position, gaps, &[])
}

pub(crate) fn arrange_weighted(
    bounds: LayoutRect,
    view_count: usize,
    _master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
    weights: &[u32],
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
    let horizontal = master_position.horizontal_split();
    let primary_origin = if horizontal {
        tiled_bounds.location.0
    } else {
        tiled_bounds.location.1
    };
    let primary_span = if horizontal {
        tiled_bounds.size.0
    } else {
        tiled_bounds.size.1
    };
    let cross_origin = if horizontal {
        tiled_bounds.location.1
    } else {
        tiled_bounds.location.0
    };
    let cross_span = if horizontal {
        tiled_bounds.size.1
    } else {
        tiled_bounds.size.0
    };
    let inner = bounded_inner_gap(primary_span, view_count, gaps.inner);
    let total_gaps = i64::from(inner)
        .saturating_mul(i64::try_from(view_count.saturating_sub(1)).unwrap_or(i64::MAX));
    let sizes = weighted_sizes(
        i64::from(primary_span).saturating_sub(total_gaps),
        view_count,
        weights,
    );
    let mut cursor = if master_position.master_low() {
        primary_origin
    } else {
        primary_origin.saturating_add(primary_span)
    };
    let mut tiles = Vec::with_capacity(view_count);

    for size in sizes {
        let primary = if master_position.master_low() {
            let primary = cursor;
            cursor = cursor.saturating_add(size).saturating_add(inner);
            primary
        } else {
            cursor = cursor.saturating_sub(size);
            let primary = cursor;
            cursor = cursor.saturating_sub(inner);
            primary
        };
        tiles.push(oriented_rect(
            horizontal,
            primary,
            cross_origin,
            size,
            cross_span,
        ));
    }
    tiles
}
