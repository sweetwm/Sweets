//! scrolling layout geometry

use sweets_config::{ColumnWidth, NarrowStrip, ScrollingConfig, SingleColumn};

use super::{
    LayoutGaps, LayoutRect,
    master_stack::{bounded_inner_gap, outer_gap_bounds, weighted_sizes},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StripColumn {
    pub(crate) members: usize,
    pub(crate) width: ColumnWidth,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Strip {
    lane: LayoutRect,
    inner: i32,
    placement: ScrollingConfig,
    members: Vec<usize>,
    starts: Vec<i32>,
    widths: Vec<i32>,
}

impl Strip {
    pub(crate) fn new(
        bounds: LayoutRect,
        gaps: LayoutGaps,
        columns: &[StripColumn],
        placement: ScrollingConfig,
    ) -> Option<Self> {
        let view_count = columns.iter().map(|column| column.members).sum::<usize>();
        if columns.is_empty() || view_count == 0 || bounds.size.0 <= 0 || bounds.size.1 <= 0 {
            return None;
        }
        let lane = outer_gap_bounds(bounds, gaps, view_count);
        let span = lane.size.0.max(1);
        let inner = bounded_inner_gap(span, 2, gaps.inner());
        let alone = columns.len() == 1 && placement.single_column() == SingleColumn::Fill;
        let widths = columns
            .iter()
            .map(|column| {
                if alone {
                    span
                } else {
                    resolve_width(column.width, span, inner)
                }
            })
            .collect::<Vec<_>>();
        let mut starts = Vec::with_capacity(widths.len());
        let mut cursor = 0_i32;
        for width in &widths {
            starts.push(cursor);
            cursor = cursor.saturating_add(*width).saturating_add(inner);
        }
        Some(Self {
            lane,
            inner,
            placement,
            members: columns.iter().map(|column| column.members).collect(),
            starts,
            widths,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.widths.len()
    }

    /// primary span of the lane the viewport shows
    pub(crate) fn span(&self) -> i32 {
        self.lane.size.0.max(1)
    }

    /// strip coordinate of a columns leading edge
    pub(crate) fn start(&self, column: usize) -> Option<i32> {
        self.starts.get(column).copied()
    }

    pub(crate) fn extent(&self) -> i32 {
        match (self.starts.last(), self.widths.last()) {
            (Some(start), Some(width)) => start.saturating_add(*width),
            _ => 0,
        }
    }

    pub(crate) fn column_at(&self, position: i32) -> usize {
        self.starts
            .iter()
            .zip(&self.widths)
            .enumerate()
            .min_by_key(|(_, (start, width))| {
                let end = start.saturating_add(**width);
                if position < **start {
                    start.saturating_sub(position)
                } else if position >= end {
                    position.saturating_sub(end).saturating_add(1)
                } else {
                    0
                }
            })
            .map_or(0, |(index, _)| index)
    }

    pub(crate) fn reveal_fit(&self, viewport: i32, column: usize) -> i32 {
        let (Some(start), Some(width)) = (self.start(column), self.widths.get(column).copied())
        else {
            return viewport;
        };
        let span = self.span();
        let end = start.saturating_add(width);
        if width >= span {
            return start;
        }
        if start >= viewport && end <= viewport.saturating_add(span) {
            return viewport;
        }
        let leading = start;
        let trailing = end.saturating_sub(span);
        if (viewport - leading).abs() <= (viewport - trailing).abs() {
            leading
        } else {
            trailing
        }
    }

    /// viewport actually used for a requested one
    pub(crate) fn place(&self, requested: i32) -> i32 {
        let span = self.span();
        let extent = self.extent();
        if self.len() == 1 {
            return match self.placement.single_column() {
                SingleColumn::Fill | SingleColumn::Start => 0,
                SingleColumn::Center => centered(span, extent),
            };
        }
        if extent <= span {
            return match self.placement.narrow_strip() {
                NarrowStrip::Center => centered(span, extent),
                NarrowStrip::Start => 0,
            };
        }
        requested.clamp(0, extent.saturating_sub(span))
    }

    /// column by column and member by member
    pub(crate) fn slots(&self, viewport: i32) -> Vec<LayoutRect> {
        let cross_span = self.lane.size.1.max(0);
        let mut slots = Vec::with_capacity(self.members.iter().sum());
        for ((start, width), members) in self.starts.iter().zip(&self.widths).zip(&self.members) {
            let x = self
                .lane
                .location
                .0
                .saturating_add(start.saturating_sub(viewport));
            let inner = bounded_inner_gap(cross_span, *members, self.inner);
            let gaps = i64::from(inner)
                .saturating_mul(i64::try_from(members.saturating_sub(1)).unwrap_or(i64::MAX));
            let heights = weighted_sizes(i64::from(cross_span).saturating_sub(gaps), *members, &[]);
            let mut y = self.lane.location.1;
            for height in heights {
                slots.push(LayoutRect::new((x, y), (*width, height)));
                y = y.saturating_add(height).saturating_add(inner);
            }
        }
        slots
    }
}

/// configured width in logical pixels, never wider than the lane
fn resolve_width(width: ColumnWidth, span: i32, inner: i32) -> i32 {
    let pixels = match width {
        ColumnWidth::Proportion(basis) => {
            let share = i64::from(span.saturating_add(inner)).saturating_mul(i64::from(basis));
            let denominator = i64::from(ColumnWidth::PROPORTION_DENOMINATOR);
            i32::try_from(share / denominator)
                .unwrap_or(i32::MAX)
                .saturating_sub(inner)
        }
        ColumnWidth::Fixed(pixels) => i32::from(pixels),
    };
    pixels.clamp(1, span.max(1))
}

fn centered(span: i32, extent: i32) -> i32 {
    if extent >= span {
        0
    } else {
        -((span - extent) / 2)
    }
}

#[cfg(test)]
mod tests;
