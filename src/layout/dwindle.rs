use super::{
    LayoutGaps, LayoutRect, MasterPosition, MasterRatio,
    master_stack::{bounded_inner_gap, effective_outer_gap},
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
    split_ratios: &[MasterRatio],
) -> Vec<LayoutRect> {
    let Some(mut remaining) = tiled_bounds(bounds, view_count, gaps) else {
        return Vec::new();
    };
    let mut targets = Vec::with_capacity(view_count);
    for split in 0..view_count.saturating_sub(1) {
        let side = split_side(master_position, split);
        let ratio = ratio_for(split, master_ratio, split_ratios);
        let (target, next, _) = divide(remaining, side, ratio, gaps.inner);
        targets.push(target);
        remaining = next;
    }
    targets.push(remaining);
    targets
}

pub(crate) fn split_span(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
    split_ratios: &[MasterRatio],
    target_split: usize,
) -> Option<i32> {
    if target_split >= view_count.saturating_sub(1) {
        return None;
    }
    let mut remaining = tiled_bounds(bounds, view_count, gaps)?;
    for split in 0..=target_split {
        let side = split_side(master_position, split);
        let ratio = ratio_for(split, master_ratio, split_ratios);
        let (_, next, span) = divide(remaining, side, ratio, gaps.inner);
        if split == target_split {
            return Some(span.max(1));
        }
        remaining = next;
    }
    None
}

pub(crate) fn split_side(master_position: MasterPosition, split: usize) -> MasterPosition {
    if split.is_multiple_of(2) {
        master_position
    } else {
        master_position.clockwise()
    }
}

fn ratio_for(split: usize, master_ratio: MasterRatio, split_ratios: &[MasterRatio]) -> MasterRatio {
    if split == 0 {
        master_ratio
    } else {
        split_ratios.get(split - 1).copied().unwrap_or_default()
    }
}

fn tiled_bounds(bounds: LayoutRect, view_count: usize, gaps: LayoutGaps) -> Option<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return None;
    }
    let outer = effective_outer_gap(gaps, view_count, width, height);
    Some(LayoutRect::new(
        (
            bounds.location.0.saturating_add(outer),
            bounds.location.1.saturating_add(outer),
        ),
        (
            width.saturating_sub(outer.saturating_mul(2)),
            height.saturating_sub(outer.saturating_mul(2)),
        ),
    ))
}

fn divide(
    bounds: LayoutRect,
    side: MasterPosition,
    ratio: MasterRatio,
    requested_gap: i32,
) -> (LayoutRect, LayoutRect, i32) {
    let horizontal = side.horizontal_split();
    let primary_span = if horizontal {
        bounds.size.0
    } else {
        bounds.size.1
    };
    let gap = bounded_inner_gap(primary_span, 2, requested_gap);
    let partition_span = primary_span.saturating_sub(gap);
    let near_extent = if partition_span <= 1 {
        partition_span
    } else {
        i32::try_from(
            i64::from(partition_span).saturating_mul(i64::from(ratio.0)) / MasterRatio::DENOMINATOR,
        )
        .unwrap_or(i32::MAX)
        .clamp(1, partition_span - 1)
    };
    let far_extent = partition_span.saturating_sub(near_extent);

    let (near, far) = match (horizontal, side.master_low()) {
        (true, true) => (
            LayoutRect::new(bounds.location, (near_extent, bounds.size.1)),
            LayoutRect::new(
                (
                    bounds
                        .location
                        .0
                        .saturating_add(near_extent)
                        .saturating_add(gap),
                    bounds.location.1,
                ),
                (far_extent, bounds.size.1),
            ),
        ),
        (true, false) => (
            LayoutRect::new(
                (
                    bounds
                        .location
                        .0
                        .saturating_add(far_extent)
                        .saturating_add(gap),
                    bounds.location.1,
                ),
                (near_extent, bounds.size.1),
            ),
            LayoutRect::new(bounds.location, (far_extent, bounds.size.1)),
        ),
        (false, true) => (
            LayoutRect::new(bounds.location, (bounds.size.0, near_extent)),
            LayoutRect::new(
                (
                    bounds.location.0,
                    bounds
                        .location
                        .1
                        .saturating_add(near_extent)
                        .saturating_add(gap),
                ),
                (bounds.size.0, far_extent),
            ),
        ),
        (false, false) => (
            LayoutRect::new(
                (
                    bounds.location.0,
                    bounds
                        .location
                        .1
                        .saturating_add(far_extent)
                        .saturating_add(gap),
                ),
                (bounds.size.0, near_extent),
            ),
            LayoutRect::new(bounds.location, (bounds.size.0, far_extent)),
        ),
    };
    (near, far, partition_span)
}
