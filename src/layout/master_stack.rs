use super::{LayoutGaps, LayoutRect, MasterPosition, MasterRatio};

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
    if view_count == 1 {
        return vec![tiled_bounds];
    }

    let horizontal_split = master_position.horizontal_split();
    let primary_span = if horizontal_split {
        tiled_bounds.size.0
    } else {
        tiled_bounds.size.1
    };
    let cross_span = if horizontal_split {
        tiled_bounds.size.1
    } else {
        tiled_bounds.size.0
    };
    let split_gap = bounded_inner_gap(primary_span, 2, gaps.inner);
    let partition_span = primary_span.saturating_sub(split_gap);
    let master_extent = if partition_span <= 1 {
        partition_span
    } else {
        i32::try_from(
            i64::from(partition_span).saturating_mul(i64::from(master_ratio.0))
                / MasterRatio::DENOMINATOR,
        )
        .unwrap_or(i32::MAX)
        .clamp(1, partition_span - 1)
    };
    let stack_extent = partition_span.saturating_sub(master_extent);
    let stack_count = view_count - 1;
    let stack_gap = bounded_inner_gap(cross_span, stack_count, gaps.inner);
    let total_stack_gaps = i64::from(stack_gap)
        .saturating_mul(i64::try_from(stack_count.saturating_sub(1)).unwrap_or(i64::MAX));
    let stack_cross_span = i64::from(cross_span).saturating_sub(total_stack_gaps);
    let stack_sizes = weighted_sizes(stack_cross_span, stack_count, stack_weights);
    let primary_origin = if horizontal_split {
        tiled_bounds.location.0
    } else {
        tiled_bounds.location.1
    };
    let cross_origin = if horizontal_split {
        tiled_bounds.location.1
    } else {
        tiled_bounds.location.0
    };
    let (master_primary, stack_primary) = if master_position.master_low() {
        (
            primary_origin,
            primary_origin
                .saturating_add(master_extent)
                .saturating_add(split_gap),
        )
    } else {
        (
            primary_origin
                .saturating_add(stack_extent)
                .saturating_add(split_gap),
            primary_origin,
        )
    };
    let mut stack_cross = cross_origin;
    let mut tiles = Vec::with_capacity(view_count);

    tiles.push(oriented_rect(
        horizontal_split,
        master_primary,
        cross_origin,
        master_extent,
        cross_span,
    ));
    for stack_size in stack_sizes {
        tiles.push(oriented_rect(
            horizontal_split,
            stack_primary,
            stack_cross,
            stack_extent,
            stack_size,
        ));
        stack_cross = stack_cross
            .saturating_add(stack_size)
            .saturating_add(stack_gap);
    }

    tiles
}

pub(super) fn oriented_rect(
    horizontal_split: bool,
    primary: i32,
    cross: i32,
    primary_extent: i32,
    cross_extent: i32,
) -> LayoutRect {
    if horizontal_split {
        LayoutRect::new((primary, cross), (primary_extent, cross_extent))
    } else {
        LayoutRect::new((cross, primary), (cross_extent, primary_extent))
    }
}

pub(super) fn weighted_sizes(total: i64, count: usize, weights: &[u32]) -> Vec<i32> {
    if count == 0 {
        return Vec::new();
    }
    let count_i64 = i64::try_from(count).unwrap_or(i64::MAX);
    if weights.len() != count || weights.iter().all(|weight| *weight == 0) {
        let base = total / count_i64;
        let extra = total % count_i64;
        return (0..count)
            .map(|index| {
                let index = i64::try_from(index).unwrap_or(i64::MAX);
                i32::try_from(base + i64::from(index < extra)).unwrap_or(i32::MAX)
            })
            .collect();
    }

    let total_weight = weights
        .iter()
        .fold(0_u64, |total, weight| {
            total.saturating_add(u64::from(*weight))
        })
        .max(1);
    let mut sizes = Vec::with_capacity(count);
    let mut remainders = Vec::with_capacity(count);
    let mut assigned = 0_i64;
    let total = u64::try_from(total.max(0)).unwrap_or(u64::MAX);
    for weight in weights {
        let product = total.saturating_mul(u64::from(*weight));
        let size = product / total_weight;
        assigned = assigned.saturating_add(i64::try_from(size).unwrap_or(i64::MAX));
        sizes.push(i32::try_from(size).unwrap_or(i32::MAX));
        remainders.push(product % total_weight);
    }

    let remaining = usize::try_from(
        i64::try_from(total)
            .unwrap_or(i64::MAX)
            .saturating_sub(assigned)
            .max(0),
    )
    .unwrap_or(usize::MAX);
    let mut order = (0..count).collect::<Vec<_>>();
    order.sort_by_key(|index| (std::cmp::Reverse(remainders[*index]), *index));
    for index in order.into_iter().take(remaining.min(count)) {
        sizes[index] = sizes[index].saturating_add(1);
    }
    sizes
}

pub(super) fn effective_outer_gap(
    gaps: LayoutGaps,
    view_count: usize,
    width: i32,
    height: i32,
) -> i32 {
    if gaps.suppresses_outer_gap(view_count) {
        return 0;
    }
    let shortest = width.min(height);
    gaps.outer.min(shortest.saturating_sub(1) / 2)
}

pub(super) fn bounded_inner_gap(span: i32, partition_count: usize, requested: i32) -> i32 {
    if partition_count <= 1 || span <= 0 {
        return 0;
    }
    let partitions = i32::try_from(partition_count).unwrap_or(i32::MAX);
    let separators = partitions.saturating_sub(1);
    requested.min(span.saturating_sub(partitions).max(0) / separators)
}
