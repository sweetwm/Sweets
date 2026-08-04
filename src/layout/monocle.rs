use super::{
    LayoutGaps, LayoutRect, MasterPosition, MasterRatio, master_stack::effective_outer_gap,
};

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

    // Monocle has one visible tiled slot regardless of how many clients are
    // kept configured behind it, so smart gaps resolve against one slot.
    let outer = effective_outer_gap(gaps, 1, width, height);
    let target = LayoutRect::new(
        (
            bounds.location.0.saturating_add(outer),
            bounds.location.1.saturating_add(outer),
        ),
        (
            width.saturating_sub(outer.saturating_mul(2)),
            height.saturating_sub(outer.saturating_mul(2)),
        ),
    );
    vec![target; view_count]
}
