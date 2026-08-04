use super::{LayoutGaps, LayoutRect, MasterPosition, MasterRatio, master_stack};

pub(crate) fn arrange(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    master_position: MasterPosition,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    let visible_slot_count = view_count.min(2);
    let mut targets = master_stack::arrange(
        bounds,
        visible_slot_count,
        master_ratio,
        master_position,
        gaps,
    );
    let Some(stack_target) = targets.get(1).copied() else {
        return targets;
    };
    targets.resize(view_count, stack_target);
    targets
}
