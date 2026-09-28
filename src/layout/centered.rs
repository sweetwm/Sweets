use super::{
    LayoutGaps, LayoutRect, MasterCount, MasterPosition, MasterRatio,
    master_stack::{
        Run, bounded_inner_gap, oriented_rect, outer_gap_bounds, split_weights, weighted_sizes,
    },
};

/// count and single-stack policy determine whether centered bands exist
#[derive(Clone, Copy)]
pub(crate) struct CenteredPolicy {
    masters: MasterCount,
    center_when_single_stack: bool,
}

impl CenteredPolicy {
    pub(crate) fn new(masters: MasterCount, center_when_single_stack: bool) -> Self {
        Self {
            masters,
            center_when_single_stack,
        }
    }
}

#[cfg(test)]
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
        CenteredPolicy::new(masters, false),
        gaps,
        &[],
    )
}

/// weights is one per tile in tiled order, masters first
pub(crate) fn arrange_weighted(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    policy: CenteredPolicy,
    gaps: LayoutGaps,
    weights: &[u32],
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let master_count = policy.masters.effective(view_count);
    if !uses_centered_bands(bounds, view_count, master_position, policy, gaps) {
        return super::master_stack_weighted(
            bounds,
            view_count,
            master_ratio,
            master_position.centered_orientation(),
            policy.masters,
            gaps,
            weights,
        );
    }

    let tiled_bounds = outer_gap_bounds(bounds, gaps, view_count);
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

    let (master_weights, stack_weights) = split_weights(weights, master_count);
    let stack_count = view_count - master_count;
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
    Run {
        horizontal_split: vertical,
        primary: master_primary,
        extent: master_extent,
        cross_origin,
        cross_span,
        inner_gap: gaps.inner,
    }
    .push(&mut tiles, master_count, master_weights);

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

/// one stack uses the high side; the unoccupied low band remains background
/// narrow work areas fall back to the ordinary split before a side band vanishes
pub(crate) fn uses_centered_bands(
    bounds: LayoutRect,
    view_count: usize,
    master_position: MasterPosition,
    policy: CenteredPolicy,
    gaps: LayoutGaps,
) -> bool {
    let stack_count = view_count.saturating_sub(policy.masters.effective(view_count));
    if stack_count == 0 || (stack_count == 1 && !policy.center_when_single_stack) {
        return false;
    }
    let tiled_bounds = outer_gap_bounds(bounds, gaps, view_count);
    let primary_span = if master_position.horizontal_split() {
        tiled_bounds.size.0
    } else {
        tiled_bounds.size.1
    };
    primary_span.saturating_sub(bounded_inner_gap(primary_span, 3, gaps.inner).saturating_mul(2))
        >= 3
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
    let tiled_bounds = outer_gap_bounds(bounds, gaps, view_count);
    let primary = if master_position.horizontal_split() {
        tiled_bounds.size.0
    } else {
        tiled_bounds.size.1
    };
    primary
        .saturating_sub(bounded_inner_gap(primary, 2, gaps.inner))
        .max(1)
}
