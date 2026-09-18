use super::{LayoutGaps, LayoutRect, MasterCount, MasterPosition, MasterRatio};

pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    masters: MasterCount,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    arrange_weighted(
        bounds,
        view_count,
        master_ratio,
        master_position,
        masters,
        gaps,
        &[],
    )
}

/// `weights` is one per tile in tiled order, masters first
pub(crate) fn arrange_weighted(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    masters: MasterCount,
    gaps: LayoutGaps,
    weights: &[u32],
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let tiled_bounds = outer_gap_bounds(bounds, gaps, view_count);
    let horizontal_split = master_position.horizontal_split();
    let (primary_origin, primary_span, cross_origin, cross_span) = if horizontal_split {
        (
            tiled_bounds.location.0,
            tiled_bounds.size.0,
            tiled_bounds.location.1,
            tiled_bounds.size.1,
        )
    } else {
        (
            tiled_bounds.location.1,
            tiled_bounds.size.1,
            tiled_bounds.location.0,
            tiled_bounds.size.0,
        )
    };
    let master_count = masters.effective(view_count);
    let stack_count = view_count - master_count;
    let run = |primary, extent| Run {
        horizontal_split,
        primary,
        extent,
        cross_origin,
        cross_span,
        inner_gap: gaps.inner,
    };
    let mut tiles = Vec::with_capacity(view_count);
    // every tile is a master, so the master area is the whole tiled area
    if stack_count == 0 {
        run(primary_origin, primary_span).push(&mut tiles, master_count, weights);
        return tiles;
    }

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
    let (master_weights, stack_weights) = split_weights(weights, master_count);
    run(master_primary, master_extent).push(&mut tiles, master_count, master_weights);
    run(stack_primary, stack_extent).push(&mut tiles, stack_count, stack_weights);
    tiles
}

/// splits per tile weights into the master area's and the stack's
pub(super) fn split_weights(weights: &[u32], master_count: usize) -> (&[u32], &[u32]) {
    (
        weights.get(..master_count).unwrap_or_default(),
        weights.get(master_count..).unwrap_or_default(),
    )
}

/// one band of tiles sharing a primary extent, stacked along the cross axis
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) horizontal_split: bool,
    pub(super) primary: i32,
    pub(super) extent: i32,
    pub(super) cross_origin: i32,
    pub(super) cross_span: i32,
    pub(super) inner_gap: i32,
}

impl Run {
    pub(super) fn push(self, tiles: &mut Vec<LayoutRect>, count: usize, weights: &[u32]) {
        let gap = bounded_inner_gap(self.cross_span, count, self.inner_gap);
        let total_gaps = i64::from(gap)
            .saturating_mul(i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX));
        let sizes = weighted_sizes(
            i64::from(self.cross_span).saturating_sub(total_gaps),
            count,
            weights,
        );
        let mut cross = self.cross_origin;
        for size in sizes {
            tiles.push(oriented_rect(
                self.horizontal_split,
                self.primary,
                cross,
                self.extent,
                size,
            ));
            cross = cross.saturating_add(size).saturating_add(gap);
        }
    }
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

/// the tiled area of `bounds` once the per-edge outer gap is removed
pub(super) fn outer_gap_bounds(
    bounds: LayoutRect,
    gaps: LayoutGaps,
    view_count: usize,
) -> LayoutRect {
    let normalized = LayoutRect::new(
        bounds.location,
        (bounds.size.0.max(0), bounds.size.1.max(0)),
    );
    if gaps.suppresses_outer_gap(view_count) {
        return normalized;
    }
    gaps.outer.inset(normalized)
}

pub(super) fn bounded_inner_gap(span: i32, partition_count: usize, requested: i32) -> i32 {
    if partition_count <= 1 || span <= 0 {
        return 0;
    }
    let partitions = i32::try_from(partition_count).unwrap_or(i32::MAX);
    let separators = partitions.saturating_sub(1);
    requested.min(span.saturating_sub(partitions).max(0) / separators)
}
