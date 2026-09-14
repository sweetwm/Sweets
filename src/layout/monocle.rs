use super::{LayoutGaps, LayoutRect, MasterPosition, MasterRatio, master_stack::outer_gap_bounds};

pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    _master_ratio: MasterRatio,
    _master_position: MasterPosition,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }

    // monocle has one visible tiled slot regardless of how many clients are
    // kept configured behind it, so smart gaps resolve against one slot.
    let target = outer_gap_bounds(bounds, gaps, 1);
    vec![target; view_count]
}
