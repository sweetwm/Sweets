use sweets_config::ColumnWidth;

use super::{Strip, StripWidth};

/// share of a column's drawn width, from either edge, that drops new column
/// beside it rather than into it
const DROP_EDGE_BAND: f64 = 0.3;

/// one column as the viewport shows it, in screen coordinates
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ShownColumn {
    pub(crate) span: (i32, i32),
    pub(crate) drawn: Option<(i32, i32)>,
    /// cross span of each member, in order
    pub(crate) members: Vec<(i32, i32)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StripDrop {
    Column(usize),
    Join { column: usize, member: usize },
}

/// which edge of a column a pointer resize drags
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StripEdge {
    Leading,
    Trailing,
}

pub(crate) fn classify_drop(columns: &[ShownColumn], point: (f64, f64)) -> StripDrop {
    let (x, y) = point;
    for (index, column) in columns.iter().enumerate() {
        let Some((low, high)) = column.drawn.filter(|(low, high)| high > low) else {
            continue;
        };
        let (low, high) = (f64::from(low), f64::from(high));
        if x < low || x >= high {
            continue;
        }
        let band = (high - low) * DROP_EDGE_BAND;
        if x < low + band {
            return StripDrop::Column(index);
        }
        if x >= high - band {
            return StripDrop::Column(index + 1);
        }
        let member = column
            .members
            .iter()
            .filter(|(top, bottom)| (f64::from(*top) + f64::from(*bottom)) / 2.0 <= y)
            .count();
        return StripDrop::Join {
            column: index,
            member,
        };
    }
    StripDrop::Column(nearest_gap(columns, x))
}

fn nearest_gap(columns: &[ShownColumn], x: f64) -> usize {
    (0..=columns.len())
        .map(|boundary| {
            let position = match (boundary.checked_sub(1), columns.get(boundary)) {
                (None, Some(next)) => f64::from(next.span.0),
                (Some(previous), None) => f64::from(columns[previous].span.1),
                (Some(previous), Some(next)) => {
                    (f64::from(columns[previous].span.1) + f64::from(next.span.0)) / 2.0
                }
                (None, None) => x,
            };
            ((position - x).abs(), boundary)
        })
        .min_by(|(first, _), (second, _)| first.total_cmp(second))
        .map_or(0, |(_, boundary)| boundary)
}

pub(crate) fn dragged_width(
    strip: &Strip,
    column: usize,
    edge: StripEdge,
    start_width: i32,
    start_viewport: i32,
    delta: i32,
) -> Option<i32> {
    let asked = match edge {
        StripEdge::Trailing => start_width.saturating_add(delta),
        StripEdge::Leading => start_width.saturating_sub(delta),
    }
    .max(strip.minimum_width(column)?);
    let fixed = ColumnWidth::Fixed(u16::try_from(asked.max(1)).unwrap_or(ColumnWidth::FIXED_MAX));
    let width = strip.resolve(column, StripWidth::Configured(fixed))?;
    if edge == StripEdge::Leading && strip.extent() > strip.span() {
        return Some(width.max(start_width.saturating_sub(start_viewport.max(0))));
    }
    Some(width)
}

pub(crate) fn compensated_viewport(
    edge: StripEdge,
    start_viewport: i32,
    start_width: i32,
    width: i32,
) -> i32 {
    match edge {
        StripEdge::Trailing => start_viewport,
        StripEdge::Leading => start_viewport.saturating_add(width.saturating_sub(start_width)),
    }
}
