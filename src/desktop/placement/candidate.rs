//! which neighbour a dragged tile has pushed into, measured against the slots
//! its grab captured

use super::TiledMove;
use crate::{desktop::ViewId, layout::LayoutRect};

pub(super) fn drop_candidate(
    grab: &TiledMove,
    live_order: &[ViewId],
    visual: LayoutRect,
) -> Option<(ViewId, bool)> {
    let origin_center = rect_center_twice(grab.visual_origin);
    let visual_center = rect_center_twice(visual);
    let movement = (
        visual_center.0.saturating_sub(origin_center.0),
        visual_center.1.saturating_sub(origin_center.1),
    );
    if movement == (0, 0) {
        return None;
    }
    let horizontal = movement.0.unsigned_abs() >= movement.1.unsigned_abs();
    let toward_high = if horizontal {
        movement.0 > 0
    } else {
        movement.1 > 0
    };
    let origin_primary = if horizontal {
        origin_center.0
    } else {
        origin_center.1
    };
    let (visual_low, visual_high) = axis_edges(visual, horizontal);
    let leading = if toward_high { visual_high } else { visual_low };

    grab.slots
        .iter()
        .enumerate()
        .filter_map(|(index, (id, slot))| {
            if *id == grab.view_id || !live_order.contains(id) {
                return None;
            }
            let target_center = rect_center_twice(*slot);
            let target_primary = if horizontal {
                target_center.0
            } else {
                target_center.1
            };
            if (toward_high && target_primary <= origin_primary)
                || (!toward_high && target_primary >= origin_primary)
            {
                return None;
            }
            let (target_low, target_high) = axis_edges(*slot, horizontal);
            let span = target_high.saturating_sub(target_low);
            if span <= 0 {
                return None;
            }
            let entry = if toward_high { target_low } else { target_high };
            let penetration = if toward_high {
                leading.saturating_sub(entry)
            } else {
                entry.saturating_sub(leading)
            };
            if penetration < 0 {
                return None;
            }
            let orthogonal_overlap = orthogonal_overlap(visual, *slot, horizontal);
            if orthogonal_overlap <= 0 {
                return None;
            }
            let travel_rank = if toward_high {
                entry
            } else {
                entry.saturating_neg()
            };
            let progress = (penetration as f64 / span as f64).clamp(0.0, 1.0);
            Some((
                orthogonal_overlap,
                travel_rank,
                std::cmp::Reverse(index),
                *id,
                progress >= grab.reorder_ratio.value(),
            ))
        })
        .max_by_key(|(overlap, travel, index, _, _)| (*overlap, *travel, *index))
        .map(|(_, _, _, id, crossed)| (id, crossed))
}

fn axis_edges(rect: LayoutRect, horizontal: bool) -> (i64, i64) {
    let (location, size) = if horizontal {
        (rect.location.0, rect.size.0)
    } else {
        (rect.location.1, rect.size.1)
    };
    let low = i64::from(location);
    (low, low.saturating_add(i64::from(size.max(0))))
}

fn orthogonal_overlap(first: LayoutRect, second: LayoutRect, horizontal: bool) -> i64 {
    let (first_low, first_high) = axis_edges(first, !horizontal);
    let (second_low, second_high) = axis_edges(second, !horizontal);
    first_high
        .min(second_high)
        .saturating_sub(first_low.max(second_low))
        .max(0)
}

fn rect_center_twice(slot: LayoutRect) -> (i64, i64) {
    (
        i64::from(slot.location.0)
            .saturating_mul(2)
            .saturating_add(i64::from(slot.size.0)),
        i64::from(slot.location.1)
            .saturating_mul(2)
            .saturating_add(i64::from(slot.size.1)),
    )
}
