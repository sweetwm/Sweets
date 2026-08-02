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
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
    stack_weights: &[u32],
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    if view_count <= 2 {
        return super::master_stack_weighted(
            bounds,
            view_count,
            master_ratio,
            master_position.centered_orientation(),
            gaps,
            stack_weights,
        );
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
    let vertical = master_position.horizontal_split();
    let primary_span = if vertical {
        tiled_bounds.size.0
    } else {
        tiled_bounds.size.1
    };
    let cross_span = if vertical {
        tiled_bounds.size.1
    } else {
        tiled_bounds.size.0
    };
    let side_gap = bounded_inner_gap(primary_span, 3, gaps.inner);
    let available = primary_span.saturating_sub(side_gap.saturating_mul(2));
    let ratio_basis = primary_span.saturating_sub(bounded_inner_gap(primary_span, 2, gaps.inner));
    let desired_master = i32::try_from(
        i64::from(ratio_basis).saturating_mul(i64::from(master_ratio.0)) / MasterRatio::DENOMINATOR,
    )
    .unwrap_or(i32::MAX);
    let master_extent = desired_master.clamp(1, available.saturating_sub(2).max(1));
    let side_total = available.saturating_sub(master_extent);
    let low_extent = side_total / 2;
    let high_extent = side_total.saturating_sub(low_extent);
    let primary_origin = if vertical {
        tiled_bounds.location.0
    } else {
        tiled_bounds.location.1
    };
    let cross_origin = if vertical {
        tiled_bounds.location.1
    } else {
        tiled_bounds.location.0
    };
    let master_primary = primary_origin
        .saturating_add(low_extent)
        .saturating_add(side_gap);
    let high_primary = master_primary
        .saturating_add(master_extent)
        .saturating_add(side_gap);

    let stack_count = view_count - 1;
    let high_count = stack_count.div_ceil(2);
    let low_count = stack_count / 2;
    let mut high_weights = Vec::with_capacity(high_count);
    let mut low_weights = Vec::with_capacity(low_count);
    for index in 0..stack_count {
        let weight = stack_weights.get(index).copied().unwrap_or(0);
        if index % 2 == 0 {
            high_weights.push(weight);
        } else {
            low_weights.push(weight);
        }
    }
    let high_sizes = column_sizes(cross_span, high_count, gaps.inner, &high_weights);
    let low_sizes = column_sizes(cross_span, low_count, gaps.inner, &low_weights);
    let high_cross_gap = bounded_inner_gap(cross_span, high_count, gaps.inner);
    let low_cross_gap = bounded_inner_gap(cross_span, low_count, gaps.inner);
    let mut high_cross = cross_origin;
    let mut low_cross = cross_origin;
    let mut high_index = 0;
    let mut low_index = 0;
    let mut tiles = Vec::with_capacity(view_count);
    tiles.push(oriented_rect(
        vertical,
        master_primary,
        cross_origin,
        master_extent,
        cross_span,
    ));

    for index in 0..stack_count {
        if index % 2 == 0 {
            let extent = high_sizes.get(high_index).copied().unwrap_or(0);
            tiles.push(oriented_rect(
                vertical,
                high_primary,
                high_cross,
                high_extent,
                extent,
            ));
            high_cross = high_cross
                .saturating_add(extent)
                .saturating_add(high_cross_gap);
            high_index += 1;
        } else {
            let extent = low_sizes.get(low_index).copied().unwrap_or(0);
            tiles.push(oriented_rect(
                vertical,
                primary_origin,
                low_cross,
                low_extent,
                extent,
            ));
            low_cross = low_cross
                .saturating_add(extent)
                .saturating_add(low_cross_gap);
            low_index += 1;
        }
    }
    tiles
}

fn column_sizes(span: i32, count: usize, gap: i32, weights: &[u32]) -> Vec<i32> {
    let gap = bounded_inner_gap(span, count, gap);
    let gaps =
        i64::from(gap).saturating_mul(i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX));
    weighted_sizes(i64::from(span).saturating_sub(gaps), count, weights)
}

pub(crate) fn resize_span(
    bounds: LayoutRect,
    view_count: usize,
    master_position: MasterPosition,
    gaps: LayoutGaps,
) -> i32 {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    let outer = effective_outer_gap(gaps, view_count, width, height);
    let primary = if master_position.horizontal_split() {
        width
    } else {
        height
    }
    .saturating_sub(outer.saturating_mul(2));
    primary
        .saturating_sub(bounded_inner_gap(primary, 2, gaps.inner))
        .max(1)
}
