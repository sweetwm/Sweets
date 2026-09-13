//! pure sizing rules of a strip's columns

use sweets_config::{ColumnWidth, CycleDirection};

use super::{Strip, StripMember, StripWidth, weighted_sizes};

/// heights sharing `total` by weight, raised to each member's minimum when
/// every minimum fits
pub(super) fn member_heights(total: i64, members: &[StripMember]) -> (Vec<i32>, bool) {
    let weights = members
        .iter()
        .map(|member| member.weight)
        .collect::<Vec<_>>();
    let weighted = || weighted_sizes(total, members.len(), &weights);
    let mut fixed: Vec<Option<i32>> = vec![None; members.len()];
    // each pass fixes at least one more member, so this ends
    for _ in 0..=members.len() {
        let taken = fixed
            .iter()
            .flatten()
            .map(|height| i64::from(*height))
            .sum::<i64>();
        let remaining = total.saturating_sub(taken);
        if remaining < 0 {
            return (weighted(), false);
        }
        let free = (0..members.len())
            .filter(|index| fixed[*index].is_none())
            .collect::<Vec<_>>();
        let free_weights = free.iter().map(|index| weights[*index]).collect::<Vec<_>>();
        let shares = weighted_sizes(remaining, free.len(), &free_weights);
        let mut raised = false;
        for (index, share) in free.iter().zip(&shares) {
            if *share < members[*index].minimum_height {
                fixed[*index] = Some(members[*index].minimum_height);
                raised = true;
            }
        }
        if raised {
            continue;
        }
        let mut heights = vec![0; members.len()];
        for (index, share) in free.iter().zip(shares) {
            heights[*index] = share;
        }
        for (index, height) in fixed.iter().enumerate() {
            if let Some(height) = height {
                heights[index] = *height;
            }
        }
        if free.is_empty()
            && let Some(last) = heights.last_mut()
        {
            *last = last.saturating_add(i32::try_from(remaining).unwrap_or(i32::MAX));
        }
        return (heights, true);
    }
    (weighted(), false)
}

/// preset after the one nearest `current`, skipping any that would not change
/// the width
pub(crate) fn next_preset(
    current: i32,
    presets: &[i32],
    direction: CycleDirection,
) -> Option<usize> {
    let nearest = presets
        .iter()
        .enumerate()
        .min_by_key(|(_, width)| (i64::from(**width) - i64::from(current)).abs())
        .map(|(index, _)| index)?;
    let len = presets.len();
    (1..=len)
        .map(|step| match direction {
            CycleDirection::Next => (nearest + step) % len,
            CycleDirection::Previous => (nearest + len - step % len) % len,
        })
        .find(|index| presets[*index] != current)
}

/// width that gives `column` all of the lane the other whole columns leave,
/// and the first column the view should start at. None when it would not grow
pub(crate) fn expanded_width(strip: &Strip, viewport: i32, column: usize) -> Option<(i32, usize)> {
    let others = strip
        .shown_whole(viewport)
        .filter(|index| *index != column)
        .collect::<Vec<_>>();
    let taken = others
        .iter()
        .filter_map(|index| strip.width(*index))
        .map(|width| width.saturating_add(strip.inner()))
        .sum::<i32>();
    let available = strip.span().saturating_sub(taken);
    let available = ColumnWidth::Fixed(u16::try_from(available.max(1)).unwrap_or(u16::MAX));
    let width = strip.resolve(column, StripWidth::Configured(available))?;
    if width <= strip.width(column)? {
        return None;
    }
    let first = others.into_iter().chain([column]).min().unwrap_or(column);
    Some((width, first))
}
