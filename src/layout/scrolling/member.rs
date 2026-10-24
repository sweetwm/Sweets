//! cross-axis preset resolution using the existing member weights

use sweets_config::ColumnWidth;

use super::{Strip, StripMember, StripWidth, resolve_width, sizing::member_heights};
use crate::layout::master_stack::bounded_inner_gap;

impl Strip {
    /// resolves a preset to a weight and the outer size that weight produces
    pub(crate) fn member_preset(
        &self,
        column: usize,
        member: usize,
        preset: ColumnWidth,
    ) -> Option<(u32, i32)> {
        let members = &self.columns.get(column)?.members;
        let span = self.cross_span();
        let inner = bounded_inner_gap(span, members.len(), self.inner);
        let gaps = i64::from(inner) * i64::try_from(members.len().checked_sub(1)?).ok()?;
        let total = i64::from(span).checked_sub(gaps)?;
        let requested = resolve_width(StripWidth::Configured(preset), span, inner);
        weight_for_size(total, members, member, requested)
    }
}

fn weight_for_size(
    total: i64,
    members: &[StripMember],
    index: usize,
    requested: i32,
) -> Option<(u32, i32)> {
    let own = members.get(index)?;
    if members.len() < 2 {
        return None;
    }
    let siblings = members
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, member)| *member)
        .collect::<Vec<_>>();
    let minimum = |member: &StripMember| i64::from(member.minimum_height.max(1));
    let maximum = total - siblings.iter().map(minimum).sum::<i64>();
    if maximum < minimum(own) {
        return None;
    }
    let target = i64::from(requested).clamp(minimum(own), maximum);
    let remaining = total - target;
    let (sizes, fits) = member_heights(remaining, &siblings);
    if !fits {
        return None;
    }
    let weight = inverse_weight(target, remaining, &siblings, &sizes)?;
    let weight = u32::try_from(weight).unwrap_or(u32::MAX).max(1);
    [
        weight.saturating_sub(1).max(1),
        weight,
        weight.saturating_add(1),
    ]
    .into_iter()
    .filter_map(|weight| {
        let mut candidate = members.to_vec();
        candidate[index].weight = weight;
        let (sizes, _) = member_heights(total, &candidate);
        let size = *sizes.get(index)?;
        Some((weight, size))
    })
    .min_by_key(|(weight, size)| {
        (
            (i64::from(*size) - target).abs(),
            weight.abs_diff(own.weight),
        )
    })
}

fn inverse_weight(
    target: i64,
    remaining: i64,
    siblings: &[StripMember],
    sizes: &[i32],
) -> Option<u128> {
    let target = u128::try_from(target).ok()?;
    let mut fixed = 0_i64;
    let mut free_weight = 0_u128;
    for (member, size) in siblings.iter().zip(sizes) {
        if *size <= member.minimum_height {
            fixed += i64::from(*size);
        } else {
            free_weight += u128::from(member.weight);
        }
    }
    if remaining > fixed && free_weight > 0 {
        return Some(target * free_weight / u128::try_from(remaining - fixed).ok()?);
    }
    siblings
        .iter()
        .filter(|member| member.minimum_height > 0)
        .map(|member| (target * u128::from(member.weight)).div_ceil(member.minimum_height as u128))
        .max()
}

#[cfg(test)]
mod tests {
    use super::{StripMember, member_heights, weight_for_size};

    #[test]
    fn preset_inverse_preserves_usable_space_and_minima_without_reweighting_siblings() {
        for total in [400, 600, 1440] {
            for (minimums, weights) in [
                ([5, 5, 5], [1000, 1000, 1000]),
                ([20, 130, 30], [1000, 1000, 1000]),
                ([60, 20, 150], [1000, 1000, 1000]),
                ([5, 5, 5], [500, 1000, 2000]),
                ([40, 100, 70], [700, 1300, 1000]),
            ] {
                let members = std::array::from_fn::<_, 3, _>(|index| StripMember {
                    weight: weights[index],
                    minimum_height: minimums[index],
                });
                for index in 0..3 {
                    for requested in 1..=total {
                        let (weight, actual) =
                            weight_for_size(total.into(), &members, index, requested)
                                .expect("minimums fit the column");
                        let mut candidate = members;
                        candidate[index].weight = weight;
                        let (sizes, fits) = member_heights(total.into(), &candidate);
                        let maximum = total
                            - minimums
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != index)
                                .map(|(_, m)| m)
                                .sum::<i32>();
                        let target = requested.clamp(minimums[index], maximum);
                        assert!(
                            (actual - target).abs() <= 1,
                            "total={total} min={minimums:?} index={index} requested={requested} actual={actual} weight={weight}"
                        );
                        assert!(fits && sizes.iter().sum::<i32>() == total);
                        assert!(sizes.iter().zip(minimums).all(|(size, min)| *size >= min));
                    }
                }
            }
        }
        assert!(
            weight_for_size(
                10,
                &[StripMember {
                    weight: 1000,
                    minimum_height: 20
                }; 3],
                0,
                5
            )
            .is_none()
        );
    }
}
