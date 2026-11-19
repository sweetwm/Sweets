//! scrolling layout geometry

use sweets_config::{
    ColumnWidth, CycleDirection, NarrowStrip, ScrollingConfig, ScrollingFocus, SingleColumn,
    StripDirection,
};

use super::{
    LayoutGaps, LayoutRect,
    master_stack::{bounded_inner_gap, oriented_rect, outer_gap_bounds, weighted_sizes},
};

mod axes;
mod member;
mod pointer;
mod sizing;

pub(crate) use axes::StripAxes;

pub(crate) use pointer::{
    ShownColumn, StripDrop, StripEdge, classify_drop, compensated_viewport, dragged_width,
    drop_shape,
};
pub(crate) use sizing::{expanded_width, next_preset};

/// width a column asks for before its members size hints clamp it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StripWidth {
    Configured(ColumnWidth),
    /// the whole lane
    Full,
}

/// outer widths a columns members accept, in logical pixels
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WidthBounds {
    pub(crate) minimum: i32,
    pub(crate) maximum: Option<i32>,
}

impl WidthBounds {
    pub(crate) const NONE: Self = Self {
        minimum: 0,
        maximum: None,
    };

    /// the maximum wins when a minimum exceeds it
    fn clamp(self, width: i32) -> i32 {
        let width = width.max(self.minimum);
        self.maximum
            .map_or(width, |maximum| width.min(maximum))
            .max(1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StripMember {
    pub(crate) weight: u32,
    /// smallest outer height this member accepts
    pub(crate) minimum_height: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StripColumn {
    pub(crate) width: StripWidth,
    pub(crate) bounds: WidthBounds,
    pub(crate) members: Vec<StripMember>,
}

impl StripColumn {
    /// one member of default weight with no size hints
    pub(crate) fn single(width: ColumnWidth) -> Self {
        Self {
            width: StripWidth::Configured(width),
            bounds: WidthBounds::NONE,
            members: vec![StripMember {
                weight: 0,
                minimum_height: 0,
            }],
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Strip {
    lane: LayoutRect,
    inner: i32,
    axes: StripAxes,
    placement: ScrollingConfig,
    columns: Vec<StripColumn>,
    starts: Vec<i32>,
    widths: Vec<i32>,
}

impl Strip {
    pub(crate) fn new(
        bounds: LayoutRect,
        gaps: LayoutGaps,
        columns: &[StripColumn],
        placement: ScrollingConfig,
        direction: StripDirection,
    ) -> Option<Self> {
        let view_count = columns
            .iter()
            .map(|column| column.members.len())
            .sum::<usize>();
        if columns.is_empty() || view_count == 0 || bounds.size.0 <= 0 || bounds.size.1 <= 0 {
            return None;
        }
        let lane = outer_gap_bounds(bounds, gaps, view_count);
        let axes = StripAxes::new(direction);
        let span = axes.along_size(lane.size).max(1);
        let inner = bounded_inner_gap(span, 2, gaps.inner());
        let alone = columns.len() == 1 && placement.single_column() == SingleColumn::Fill;
        let widths = columns
            .iter()
            .map(|column| {
                if alone {
                    span
                } else {
                    column
                        .bounds
                        .clamp(resolve_width(column.width, span, inner))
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
            axes,
            placement,
            columns: columns.to_vec(),
            starts,
            widths,
        })
    }

    pub(crate) fn axes(&self) -> StripAxes {
        self.axes
    }

    pub(crate) fn len(&self) -> usize {
        self.widths.len()
    }

    /// primary span of the lane the viewport shows
    pub(crate) fn span(&self) -> i32 {
        self.axes().along_size(self.lane.size).max(1)
    }

    fn cross_span(&self) -> i32 {
        self.axes().across_size(self.lane.size).max(0)
    }

    pub(crate) fn inner(&self) -> i32 {
        self.inner
    }

    /// strip coordinate of a columns leading edge
    pub(crate) fn start(&self, column: usize) -> Option<i32> {
        self.starts.get(column).copied()
    }

    pub(crate) fn step_start(&self, viewport: i32, direction: CycleDirection) -> i32 {
        match direction {
            CycleDirection::Next => self
                .start(self.starts.partition_point(|start| *start <= viewport))
                .unwrap_or_else(|| self.extent()),
            CycleDirection::Previous => self
                .starts
                .partition_point(|start| *start < viewport)
                .checked_sub(1)
                .and_then(|index| self.start(index))
                .unwrap_or(0),
        }
    }

    pub(crate) fn width(&self, column: usize) -> Option<i32> {
        self.widths.get(column).copied()
    }

    /// width a column would take if it asked for width
    pub(crate) fn resolve(&self, column: usize, width: StripWidth) -> Option<i32> {
        let bounds = self.columns.get(column)?.bounds;
        Some(bounds.clamp(resolve_width(width, self.span(), self.inner)))
    }

    /// narrowest width a keyboard step may leave a column at
    pub(crate) fn minimum_width(&self, column: usize) -> Option<i32> {
        self.resolve(
            column,
            StripWidth::Configured(ColumnWidth::Proportion(ColumnWidth::PROPORTION_MIN)),
        )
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

    /// columns the viewport shows whole
    pub(crate) fn shown_whole(&self, viewport: i32) -> impl DoubleEndedIterator<Item = usize> + '_ {
        let end = viewport.saturating_add(self.span());
        self.starts
            .iter()
            .zip(&self.widths)
            .enumerate()
            .filter(move |(_, (start, width))| {
                **start >= viewport && start.saturating_add(**width) <= end
            })
            .map(|(index, _)| index)
    }

    pub(crate) fn center_visible(&self, viewport: i32, focused: usize) -> i32 {
        let mut shown = self.shown_whole(viewport);
        if let Some(first) = shown.next() {
            let last = shown.next_back().unwrap_or(first);
            if (first..=last).contains(&focused)
                && let (Some(start), Some((_, end))) = (self.start(first), self.span_of(last))
            {
                return start.saturating_add(centered(self.span(), end.saturating_sub(start)));
            }
        }
        self.reveal_center(viewport, focused)
    }

    /// viewport, a reveal of column asks for under policy
    pub(crate) fn reveal(
        &self,
        viewport: i32,
        column: usize,
        policy: ScrollingFocus,
        anchor: Option<usize>,
    ) -> i32 {
        match policy {
            ScrollingFocus::Fit => self.reveal_fit(viewport, column),
            ScrollingFocus::Center => self.reveal_center(viewport, column),
            ScrollingFocus::CenterOnOverflow => {
                if self.share_the_lane(anchor, column) {
                    self.reveal_fit(viewport, column)
                } else {
                    self.reveal_center(viewport, column)
                }
            }
        }
    }

    /// whether both columns can be shown at once
    fn share_the_lane(&self, anchor: Option<usize>, column: usize) -> bool {
        let Some(anchor) = anchor else {
            return true;
        };
        let (Some(first), Some(second)) = (self.span_of(anchor), self.span_of(column)) else {
            return true;
        };
        let start = first.0.min(second.0);
        let end = first.1.max(second.1);
        end.saturating_sub(start) <= self.span()
    }

    /// a column's strip start and end
    fn span_of(&self, column: usize) -> Option<(i32, i32)> {
        let start = self.start(column)?;
        let width = self.width(column)?;
        Some((start, start.saturating_add(width)))
    }

    fn reveal_center(&self, viewport: i32, column: usize) -> i32 {
        let (Some(start), Some(width)) = (self.start(column), self.width(column)) else {
            return viewport;
        };
        start.saturating_add(centered(self.span(), width))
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

    /// member heights of every column and whether every columns minimums fit
    pub(crate) fn heights(&self) -> (Vec<Vec<i32>>, bool) {
        let cross_span = self.cross_span();
        let mut all_fit = true;
        let heights = self
            .columns
            .iter()
            .map(|column| {
                let count = column.members.len();
                let inner = bounded_inner_gap(cross_span, count, self.inner);
                let gaps = i64::from(inner)
                    .saturating_mul(i64::try_from(count.saturating_sub(1)).unwrap_or(i64::MAX));
                let (heights, fits) = sizing::member_heights(
                    i64::from(cross_span).saturating_sub(gaps),
                    &column.members,
                );
                all_fit &= fits;
                heights
            })
            .collect();
        (heights, all_fit)
    }

    /// column by column and member by member
    pub(crate) fn slots(&self, viewport: i32) -> Vec<LayoutRect> {
        let axes = self.axes();
        let cross_span = self.cross_span();
        let (lane_start, lane_end) = axes.screen_span(self.lane);
        let (cross_start, _) = axes.across_screen_span(self.lane);
        let (heights, _) = self.heights();
        let mut slots = Vec::with_capacity(self.columns.iter().map(|c| c.members.len()).sum());
        for ((start, width), heights) in self.starts.iter().zip(&self.widths).zip(heights) {
            let offset = start.saturating_sub(viewport);
            let primary = if axes.reversed() {
                lane_end.saturating_sub(offset).saturating_sub(*width)
            } else {
                lane_start.saturating_add(offset)
            };
            let inner = bounded_inner_gap(cross_span, heights.len(), self.inner);
            let mut cross = cross_start;
            for height in heights {
                slots.push(oriented_rect(
                    axes.horizontal(),
                    primary,
                    cross,
                    *width,
                    height,
                ));
                cross = cross.saturating_add(height).saturating_add(inner);
            }
        }
        slots
    }
}

/// asked for width in logical pixels, never wider than the lane
fn resolve_width(width: StripWidth, span: i32, inner: i32) -> i32 {
    let pixels = match width {
        StripWidth::Full => span,
        StripWidth::Configured(ColumnWidth::Proportion(basis)) => {
            let share = i64::from(span.saturating_add(inner)).saturating_mul(i64::from(basis));
            let denominator = i64::from(ColumnWidth::PROPORTION_DENOMINATOR);
            i32::try_from(share / denominator)
                .unwrap_or(i32::MAX)
                .saturating_sub(inner)
        }
        StripWidth::Configured(ColumnWidth::Fixed(pixels)) => i32::from(pixels),
    };
    pixels.clamp(1, span.max(1))
}

/// proportion whose resolution is pixels or one pixel more
pub(crate) fn proportion_for(pixels: i32, span: i32, inner: i32) -> ColumnWidth {
    let denominator = i64::from(ColumnWidth::PROPORTION_DENOMINATOR);
    let whole = i64::from(span.saturating_add(inner)).max(1);
    let basis = (i64::from(pixels.saturating_add(inner)) * denominator + whole - 1) / whole;
    let basis = basis.clamp(
        i64::from(ColumnWidth::PROPORTION_MIN),
        i64::from(ColumnWidth::PROPORTION_DENOMINATOR),
    );
    ColumnWidth::Proportion(u16::try_from(basis).unwrap_or(ColumnWidth::PROPORTION_DENOMINATOR))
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
