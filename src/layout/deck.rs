use super::{LayoutGaps, LayoutRect, MasterCount, MasterPosition, MasterRatio, master_stack};

/// masters are always equal: deck resizes only its master/stack divider
pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    masters: MasterCount,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    let master_count = masters.effective(view_count);
    let visible_slot_count = view_count.min(master_count.saturating_add(1));
    let mut targets = master_stack::arrange(
        bounds,
        visible_slot_count,
        master_ratio,
        master_position,
        masters,
        gaps,
    );
    if visible_slot_count == master_count {
        return targets;
    }
    let Some(stack_target) = targets.last().copied() else {
        return targets;
    };
    targets.resize(view_count, stack_target);
    targets
}
