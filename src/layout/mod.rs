mod centered;
mod columns;
mod deck;
mod dwindle;
mod edges;
mod grid;
#[cfg(test)]
mod master_count_tests;
mod master_stack;
mod monocle;
mod scrolling;

#[cfg(test)]
pub(crate) use centered::arrange as centered;
pub(crate) use centered::{
    arrange_weighted as centered_weighted, resize_span as centered_resize_span,
};
#[cfg(test)]
pub(crate) use columns::arrange as columns;
pub(crate) use columns::arrange_weighted as columns_weighted;
pub(crate) use deck::arrange as deck;
#[cfg(test)]
pub(crate) use dwindle::arrange as dwindle;
pub(crate) use dwindle::{
    arrange_weighted as dwindle_weighted, split_side as dwindle_split_side,
    split_span as dwindle_split_span,
};
pub(crate) use edges::LayoutEdges;
#[cfg(test)]
pub(crate) use grid::arrange as grid;
pub(crate) use grid::{arrange_weighted as grid_weighted, dimensions as grid_dimensions};
pub(crate) use master_stack::{arrange as master_stack, arrange_weighted as master_stack_weighted};
pub(crate) use monocle::arrange as monocle;
pub(crate) use scrolling::{
    ShownColumn, Strip, StripAxes, StripColumn, StripDrop, StripEdge, StripMember, StripWidth,
    WidthBounds, classify_drop, compensated_viewport, dragged_width, drop_shape, expanded_width,
    next_preset, proportion_for,
};
pub(crate) use sweets_config::LayoutKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LayoutRect {
    pub(crate) location: (i32, i32),
    pub(crate) size: (i32, i32),
}

impl LayoutRect {
    pub(crate) fn new(location: (i32, i32), size: (i32, i32)) -> Self {
        Self { location, size }
    }

    pub(crate) fn inset(self, amount: i32) -> Self {
        let amount = amount
            .max(0)
            .min(self.size.0.max(0).saturating_sub(1) / 2)
            .min(self.size.1.max(0).saturating_sub(1) / 2);
        Self::new(
            (
                self.location.0.saturating_add(amount),
                self.location.1.saturating_add(amount),
            ),
            (
                self.size.0.saturating_sub(amount.saturating_mul(2)),
                self.size.1.saturating_sub(amount.saturating_mul(2)),
            ),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LayoutBorder {
    pub(crate) width: i32,
    pub(crate) smart: bool,
}

impl LayoutBorder {
    pub(crate) fn from_config(config: &sweets_config::BorderConfig) -> Self {
        Self {
            width: i32::from(config.width()),
            smart: config.smart(),
        }
    }
}

impl Default for LayoutBorder {
    fn default() -> Self {
        Self {
            width: 2,
            smart: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct LayoutStyleOverride {
    border_width: Option<i32>,
    gaps_inner: Option<i32>,
    gaps_outer: Option<LayoutEdges>,
    gaps_smart: Option<bool>,
    corner_radius: Option<sweets_config::CornerRadius>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayoutStyleOverrides {
    styles: [LayoutStyleOverride; LayoutKind::ALL.len()],
}

impl LayoutStyleOverrides {
    pub(crate) fn from_config(config: sweets_config::LayoutStylesConfig) -> Self {
        Self {
            styles: LayoutKind::ALL.map(|layout| {
                let style = config.get(layout);
                LayoutStyleOverride {
                    border_width: style.border().width().map(i32::from),
                    gaps_inner: style.gaps().inner().map(i32::from),
                    gaps_outer: style.gaps().outer().map(LayoutEdges::from_config),
                    gaps_smart: style.gaps().smart(),
                    corner_radius: style.window().corner_radius(),
                }
            }),
        }
    }

    pub(crate) fn border_width(self, layout: LayoutKind) -> Option<i32> {
        self.styles[layout_index(layout)].border_width
    }

    pub(crate) fn gaps(self, layout: LayoutKind, fallback: LayoutGaps) -> LayoutGaps {
        let style = self.styles[layout_index(layout)];
        LayoutGaps::new(
            style.gaps_inner.unwrap_or(fallback.inner),
            style.gaps_outer.unwrap_or(fallback.outer),
            style.gaps_smart.unwrap_or(fallback.smart),
        )
    }

    pub(crate) fn corner_radius(self, layout: LayoutKind) -> Option<sweets_config::CornerRadius> {
        self.styles[layout_index(layout)].corner_radius
    }

    #[cfg(test)]
    pub(crate) fn with_border_widths(widths: &[(LayoutKind, i32)]) -> Self {
        let mut overrides = Self::default();
        for (layout, width) in widths {
            overrides.styles[layout_index(*layout)].border_width = Some((*width).max(0));
        }
        overrides
    }

    #[cfg(test)]
    pub(crate) fn with_gaps(
        mut self,
        layout: LayoutKind,
        inner: Option<i32>,
        outer: Option<LayoutEdges>,
        smart: Option<bool>,
    ) -> Self {
        let style = &mut self.styles[layout_index(layout)];
        style.gaps_inner = inner.map(|value| value.max(0));
        style.gaps_outer = outer;
        style.gaps_smart = smart;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_corner_radius(
        mut self,
        layout: LayoutKind,
        radius: sweets_config::CornerRadius,
    ) -> Self {
        self.styles[layout_index(layout)].corner_radius = Some(radius);
        self
    }
}

const fn layout_index(layout: LayoutKind) -> usize {
    match layout {
        LayoutKind::Tile => 0,
        LayoutKind::Monocle => 1,
        LayoutKind::Centered => 2,
        LayoutKind::Grid => 3,
        LayoutKind::Columns => 4,
        LayoutKind::Deck => 5,
        LayoutKind::Dwindle => 6,
        LayoutKind::Scrolling => 7,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayoutGaps {
    inner: i32,
    outer: LayoutEdges,
    smart: bool,
}

impl LayoutGaps {
    pub(crate) fn new(inner: i32, outer: LayoutEdges, smart: bool) -> Self {
        Self {
            inner: inner.max(0),
            outer,
            smart,
        }
    }

    /// the same outer margin on all four edges
    #[cfg(test)]
    pub(crate) fn uniform(inner: i32, outer: i32, smart: bool) -> Self {
        Self::new(inner, LayoutEdges::uniform(outer), smart)
    }

    pub(crate) fn from_config(config: &sweets_config::GapsConfig) -> Self {
        Self::new(
            i32::from(config.inner()),
            LayoutEdges::from_config(config.outer()),
            config.smart(),
        )
    }

    pub(crate) fn maximize_bounds(self, bounds: LayoutRect) -> LayoutRect {
        self.outer.inset(bounds)
    }

    /// the gap inserted once between two adjacent slots
    pub(crate) fn inner(self) -> i32 {
        self.inner
    }

    pub(crate) fn suppresses_outer_gap(self, visible_slot_count: usize) -> bool {
        self.smart && visible_slot_count == 1
    }

    pub(crate) fn smart_enabled(self) -> bool {
        self.smart
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MasterRatio(u16);

impl MasterRatio {
    const DENOMINATOR: i64 = 10_000;
    const MIN: u16 = 1_000;
    const MAX: u16 = 9_000;
    const STEP: i32 = 500;

    pub(crate) fn new(percent: u8) -> Self {
        Self(
            u16::from(percent)
                .saturating_mul(100)
                .clamp(Self::MIN, Self::MAX),
        )
    }

    pub(crate) fn adjust(&mut self, grow: bool) -> bool {
        let delta = if grow { Self::STEP } else { -Self::STEP };
        let next = i32::from(self.0)
            .saturating_add(delta)
            .clamp(i32::from(Self::MIN), i32::from(Self::MAX));
        let next = u16::try_from(next).unwrap_or(Self::MAX);
        if next == self.0 {
            return false;
        }
        self.0 = next;
        true
    }

    pub(crate) fn resized_by(self, delta: i32, span: i32) -> Self {
        let ratio_delta = rounded_div(
            i64::from(delta).saturating_mul(Self::DENOMINATOR),
            i64::from(span.max(1)),
        );
        let next = i64::from(self.0)
            .saturating_add(ratio_delta)
            .clamp(i64::from(Self::MIN), i64::from(Self::MAX));
        Self(u16::try_from(next).unwrap_or(Self::MAX))
    }
}

impl Default for MasterRatio {
    fn default() -> Self {
        Self(5_000)
    }
}

/// how many tiled slots a master/stack layout gives its master area
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MasterCount(u8);

impl MasterCount {
    pub(crate) const ONE: Self = Self(sweets_config::MasterCount::MIN);

    pub(crate) fn new(count: u8) -> Self {
        Self(count.clamp(
            sweets_config::MasterCount::MIN,
            sweets_config::MasterCount::MAX,
        ))
    }

    pub(crate) fn get(self) -> usize {
        usize::from(self.0)
    }

    /// the masters view_count tiles actually have, no master slot is empty
    pub(crate) fn effective(self, view_count: usize) -> usize {
        self.get().min(view_count)
    }
}

impl Default for MasterCount {
    fn default() -> Self {
        Self::ONE
    }
}

impl From<sweets_config::MasterCount> for MasterCount {
    fn from(count: sweets_config::MasterCount) -> Self {
        Self::new(count.get())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MasterPosition {
    #[default]
    Left,
    Top,
    Right,
    Bottom,
}

impl From<sweets_config::MasterPosition> for MasterPosition {
    fn from(position: sweets_config::MasterPosition) -> Self {
        match position {
            sweets_config::MasterPosition::Left => Self::Left,
            sweets_config::MasterPosition::Right => Self::Right,
            sweets_config::MasterPosition::Top => Self::Top,
            sweets_config::MasterPosition::Bottom => Self::Bottom,
        }
    }
}

impl MasterPosition {
    pub(crate) fn clockwise(self) -> Self {
        match self {
            Self::Left => Self::Top,
            Self::Top => Self::Right,
            Self::Right => Self::Bottom,
            Self::Bottom => Self::Left,
        }
    }

    pub(crate) fn counterclockwise(self) -> Self {
        match self {
            Self::Left => Self::Bottom,
            Self::Bottom => Self::Right,
            Self::Right => Self::Top,
            Self::Top => Self::Left,
        }
    }

    pub(crate) fn horizontal_split(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub(crate) fn master_low(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }

    pub(crate) fn centered_orientation(self) -> Self {
        if self.horizontal_split() {
            Self::Left
        } else {
            Self::Top
        }
    }

    pub(crate) fn toggle_centered_orientation(self) -> Self {
        if self.horizontal_split() {
            Self::Top
        } else {
            Self::Left
        }
    }
}

/// which axis a corner resolves along when a slide direction is derived from a
/// slot
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SlideTie {
    #[default]
    Horizontal,
    Vertical,
}

impl SlideTie {
    pub(crate) fn for_slot(
        layout: LayoutKind,
        master_position: MasterPosition,
        strip: sweets_config::StripDirection,
        index: usize,
        count: usize,
    ) -> Self {
        match layout {
            LayoutKind::Tile | LayoutKind::Centered | LayoutKind::Deck | LayoutKind::Columns => {
                if master_position.horizontal_split() {
                    Self::Vertical
                } else {
                    Self::Horizontal
                }
            }
            LayoutKind::Dwindle => {
                let side = dwindle_split_side(master_position, dwindle_split_for(index, count));
                if side.horizontal_split() {
                    Self::Horizontal
                } else {
                    Self::Vertical
                }
            }
            LayoutKind::Grid | LayoutKind::Monocle => Self::Horizontal,
            // column stacks its members across the scroll axis
            LayoutKind::Scrolling => {
                if strip.horizontal() {
                    Self::Vertical
                } else {
                    Self::Horizontal
                }
            }
        }
    }
}

/// the dwindle split that put the slot at "index" beside a sibling
const fn dwindle_split_for(index: usize, count: usize) -> usize {
    let last = count.saturating_sub(2);
    if index < last { index } else { last }
}

fn rounded_div(numerator: i64, denominator: i64) -> i64 {
    let denominator = denominator.max(1);
    if numerator.is_negative() {
        -((-numerator + denominator / 2) / denominator)
    } else {
        (numerator + denominator / 2) / denominator
    }
}

#[cfg(test)]
mod tests {
    use sweets_config::StripDirection;

    use super::{
        LayoutEdges, LayoutGaps, LayoutKind, LayoutRect, MasterCount, MasterPosition, MasterRatio,
        SlideTie, centered, centered_weighted, columns, columns_weighted, deck, dwindle,
        dwindle_weighted, grid, grid_weighted, master_stack, monocle,
    };

    #[test]
    fn a_per_side_outer_gap_reaches_every_layout_and_keeps_its_sides() {
        let bounds = LayoutRect::new((100, 200), (1000, 800));
        let gaps = LayoutGaps::new(0, LayoutEdges::new(4, 12, 8, 16), false);
        let ratio = MasterRatio::new(50);
        let position = MasterPosition::Left;
        let tiled = LayoutRect::new((108, 204), (976, 784));

        for slots in [
            master_stack(bounds, 1, ratio, position, MasterCount::ONE, gaps),
            centered(bounds, 1, ratio, position, MasterCount::ONE, gaps),
            columns(bounds, 1, ratio, position, gaps),
            grid(bounds, 1, ratio, position, gaps),
            dwindle(bounds, 1, ratio, position, gaps),
            deck(bounds, 1, ratio, position, MasterCount::ONE, gaps),
            monocle(bounds, 1, ratio, position, gaps),
        ] {
            assert_eq!(slots, vec![tiled]);
        }

        // smart gaps hide the whole margin rather than only the sides that
        // happen to be equal
        let smart = LayoutGaps::new(0, LayoutEdges::new(4, 12, 8, 16), true);
        assert_eq!(
            master_stack(bounds, 1, ratio, position, MasterCount::ONE, smart),
            vec![bounds]
        );
    }

    #[test]
    fn a_master_stack_layout_ties_a_corner_to_its_own_stack_axis() {
        for layout in [
            LayoutKind::Tile,
            LayoutKind::Centered,
            LayoutKind::Deck,
            LayoutKind::Columns,
        ] {
            for position in [MasterPosition::Left, MasterPosition::Right] {
                assert_eq!(
                    SlideTie::for_slot(layout, position, StripDirection::Right, 2, 4),
                    SlideTie::Vertical,
                    "{layout:?} with the master on the {position:?}"
                );
            }
            for position in [MasterPosition::Top, MasterPosition::Bottom] {
                assert_eq!(
                    SlideTie::for_slot(layout, position, StripDirection::Right, 2, 4),
                    SlideTie::Horizontal,
                    "{layout:?} with the master on the {position:?}"
                );
            }
        }

        for layout in [LayoutKind::Grid, LayoutKind::Monocle] {
            for position in [
                MasterPosition::Left,
                MasterPosition::Right,
                MasterPosition::Top,
                MasterPosition::Bottom,
            ] {
                assert_eq!(
                    SlideTie::for_slot(layout, position, StripDirection::Right, 2, 4),
                    SlideTie::Horizontal,
                    "{layout:?} with the master on the {position:?}"
                );
            }
        }

        // a column stacks across the scroll axis, whatever master position says
        for (strip, tie) in [
            (StripDirection::Right, SlideTie::Vertical),
            (StripDirection::Left, SlideTie::Vertical),
            (StripDirection::Down, SlideTie::Horizontal),
            (StripDirection::Up, SlideTie::Horizontal),
        ] {
            assert_eq!(
                SlideTie::for_slot(LayoutKind::Scrolling, MasterPosition::Top, strip, 2, 4),
                tie,
                "a {strip:?} strip"
            );
        }
    }

    /// dwindle is the one layout whose answer changes down the tree, because
    /// its split axis alternates with depth
    #[test]
    fn a_dwindle_slot_ties_a_corner_to_the_split_that_carved_it() {
        let tie = |index, count| {
            SlideTie::for_slot(
                LayoutKind::Dwindle,
                MasterPosition::Left,
                StripDirection::Right,
                index,
                count,
            )
        };
        assert_eq!(tie(0, 4), SlideTie::Horizontal);
        assert_eq!(tie(1, 4), SlideTie::Vertical);
        assert_eq!(tie(2, 4), SlideTie::Horizontal);

        assert_eq!(tie(3, 4), SlideTie::Horizontal);
        assert_eq!(tie(2, 3), SlideTie::Vertical);
        assert_eq!(tie(1, 2), SlideTie::Horizontal);

        let rotated = |index, count| {
            SlideTie::for_slot(
                LayoutKind::Dwindle,
                MasterPosition::Top,
                StripDirection::Right,
                index,
                count,
            )
        };
        assert_eq!(rotated(0, 4), SlideTie::Vertical);
        assert_eq!(rotated(1, 4), SlideTie::Horizontal);
        assert_eq!(rotated(2, 4), SlideTie::Vertical);
    }

    #[test]
    fn new_master_owns_left_half_and_stack_partitions_the_right() {
        let tiles = master_stack(
            LayoutRect::new((10, 20), (801, 601)),
            4,
            MasterRatio::default(),
            MasterPosition::Left,
            MasterCount::ONE,
            LayoutGaps::default(),
        );

        assert_eq!(tiles[0], LayoutRect::new((10, 20), (400, 601)));
        assert_eq!(tiles[1], LayoutRect::new((410, 20), (401, 201)));
        assert_eq!(tiles[2], LayoutRect::new((410, 221), (401, 200)));
        assert_eq!(tiles[3], LayoutRect::new((410, 421), (401, 200)));
    }

    #[test]
    fn centered_master_alternates_balanced_high_and_low_side_stacks() {
        let bounds = LayoutRect::new((0, 0), (1200, 800));
        assert_eq!(
            centered(
                bounds,
                5,
                MasterRatio::default(),
                MasterPosition::Left,
                MasterCount::ONE,
                LayoutGaps::default(),
            ),
            vec![
                LayoutRect::new((300, 0), (600, 800)),
                LayoutRect::new((900, 0), (300, 400)),
                LayoutRect::new((0, 0), (300, 400)),
                LayoutRect::new((900, 400), (300, 400)),
                LayoutRect::new((0, 400), (300, 400)),
            ]
        );
    }

    #[test]
    fn centered_horizontal_orientation_rotates_geometry_without_reordering() {
        let bounds = LayoutRect::new((0, 0), (1200, 800));
        assert_eq!(
            centered(
                bounds,
                5,
                MasterRatio::default(),
                MasterPosition::Top,
                MasterCount::ONE,
                LayoutGaps::default(),
            ),
            vec![
                LayoutRect::new((0, 200), (1200, 400)),
                LayoutRect::new((0, 600), (600, 200)),
                LayoutRect::new((0, 0), (600, 200)),
                LayoutRect::new((600, 600), (600, 200)),
                LayoutRect::new((600, 0), (600, 200)),
            ]
        );
    }

    #[test]
    fn centered_two_window_case_degrades_to_a_plain_split() {
        let bounds = LayoutRect::new((0, 0), (1000, 600));
        assert_eq!(
            centered(
                bounds,
                2,
                MasterRatio::default(),
                MasterPosition::Left,
                MasterCount::ONE,
                LayoutGaps::default(),
            ),
            vec![
                LayoutRect::new((0, 0), (500, 600)),
                LayoutRect::new((500, 0), (500, 600)),
            ]
        );
    }

    #[test]
    fn centered_side_columns_apply_weights_independently() {
        let tiles = centered_weighted(
            LayoutRect::new((0, 0), (1200, 800)),
            5,
            MasterRatio::default(),
            MasterPosition::Left,
            MasterCount::ONE,
            LayoutGaps::default(),
            &[1, 3, 1, 1, 3],
        );
        assert_eq!(tiles[1].size.1, 600);
        assert_eq!(tiles[3].size.1, 200);
        assert_eq!(tiles[2].size.1, 200);
        assert_eq!(tiles[4].size.1, 600);
    }

    #[test]
    fn columns_rotate_reverse_and_preserve_per_window_weights() {
        let bounds = LayoutRect::new((10, 20), (800, 600));
        let gaps = LayoutGaps::uniform(10, 10, false);
        let expected = [
            (
                MasterPosition::Left,
                vec![
                    LayoutRect::new((20, 30), (190, 580)),
                    LayoutRect::new((220, 30), (380, 580)),
                    LayoutRect::new((610, 30), (190, 580)),
                ],
            ),
            (
                MasterPosition::Top,
                vec![
                    LayoutRect::new((20, 30), (780, 140)),
                    LayoutRect::new((20, 180), (780, 280)),
                    LayoutRect::new((20, 470), (780, 140)),
                ],
            ),
            (
                MasterPosition::Right,
                vec![
                    LayoutRect::new((610, 30), (190, 580)),
                    LayoutRect::new((220, 30), (380, 580)),
                    LayoutRect::new((20, 30), (190, 580)),
                ],
            ),
            (
                MasterPosition::Bottom,
                vec![
                    LayoutRect::new((20, 470), (780, 140)),
                    LayoutRect::new((20, 180), (780, 280)),
                    LayoutRect::new((20, 30), (780, 140)),
                ],
            ),
        ];

        for (position, expected) in expected {
            assert_eq!(
                columns_weighted(
                    bounds,
                    3,
                    MasterRatio::default(),
                    position,
                    gaps,
                    &[1, 2, 1],
                ),
                expected
            );
        }
        assert_eq!(
            columns(
                bounds,
                1,
                MasterRatio::new(90),
                MasterPosition::Left,
                LayoutGaps::uniform(10, 10, true),
            ),
            vec![bounds]
        );
    }

    #[test]
    fn grid_stretches_the_short_last_row_and_preserves_exact_boundaries() {
        let bounds = LayoutRect::new((10, 20), (1001, 701));
        let gaps = LayoutGaps::uniform(10, 10, false);
        assert_eq!(
            grid(
                bounds,
                5,
                MasterRatio::new(90),
                MasterPosition::Bottom,
                gaps,
            ),
            vec![
                LayoutRect::new((20, 30), (321, 336)),
                LayoutRect::new((351, 30), (320, 336)),
                LayoutRect::new((681, 30), (320, 336)),
                LayoutRect::new((20, 376), (486, 335)),
                LayoutRect::new((516, 376), (485, 335)),
            ]
        );
    }

    #[test]
    fn grid_applies_column_weights_per_row_and_row_weights_across_the_grid() {
        let tiles = grid_weighted(
            LayoutRect::new((0, 0), (1200, 800)),
            5,
            MasterRatio::default(),
            MasterPosition::Left,
            LayoutGaps::default(),
            &[1, 2, 1, 3, 1],
            &[1, 3],
        );
        assert_eq!(tiles[0], LayoutRect::new((0, 0), (300, 200)));
        assert_eq!(tiles[1], LayoutRect::new((300, 0), (600, 200)));
        assert_eq!(tiles[2], LayoutRect::new((900, 0), (300, 200)));
        assert_eq!(tiles[3], LayoutRect::new((0, 200), (900, 600)));
        assert_eq!(tiles[4], LayoutRect::new((900, 200), (300, 600)));

        let expanded = grid_weighted(
            LayoutRect::new((0, 0), (900, 1000)),
            7,
            MasterRatio::default(),
            MasterPosition::Left,
            LayoutGaps::default(),
            &[],
            &[1_000, 3_000],
        );
        assert_eq!(expanded[0].size.1, 200);
        assert_eq!(expanded[3].size.1, 600);
        assert_eq!(expanded[6].size.1, 200);
    }

    #[test]
    fn monocle_assigns_one_smart_gapped_slot_to_every_tiled_view() {
        let bounds = LayoutRect::new((10, 20), (1000, 700));
        let target = LayoutRect::new((18, 28), (984, 684));
        assert_eq!(
            monocle(
                bounds,
                3,
                MasterRatio::new(90),
                MasterPosition::Bottom,
                LayoutGaps::uniform(32, 8, false),
            ),
            vec![target; 3]
        );
        assert_eq!(
            monocle(
                bounds,
                3,
                MasterRatio::default(),
                MasterPosition::Left,
                LayoutGaps::uniform(32, 8, true),
            ),
            vec![bounds; 3]
        );
    }

    #[test]
    fn deck_shares_one_stack_slot_in_all_four_master_orientations() {
        let bounds = LayoutRect::new((0, 0), (1000, 600));
        let cases = [
            (
                MasterPosition::Left,
                LayoutRect::new((0, 0), (500, 600)),
                LayoutRect::new((500, 0), (500, 600)),
            ),
            (
                MasterPosition::Top,
                LayoutRect::new((0, 0), (1000, 300)),
                LayoutRect::new((0, 300), (1000, 300)),
            ),
            (
                MasterPosition::Right,
                LayoutRect::new((500, 0), (500, 600)),
                LayoutRect::new((0, 0), (500, 600)),
            ),
            (
                MasterPosition::Bottom,
                LayoutRect::new((0, 300), (1000, 300)),
                LayoutRect::new((0, 0), (1000, 300)),
            ),
        ];

        for (position, master, stack) in cases {
            assert_eq!(
                deck(
                    bounds,
                    4,
                    MasterRatio::default(),
                    position,
                    MasterCount::ONE,
                    LayoutGaps::default(),
                ),
                vec![master, stack, stack, stack],
            );
        }
    }

    #[test]
    fn dwindle_rotates_the_complete_recursive_topology() {
        let bounds = LayoutRect::new((0, 0), (1000, 600));
        let cases = [
            (
                MasterPosition::Left,
                vec![
                    LayoutRect::new((0, 0), (500, 600)),
                    LayoutRect::new((500, 0), (500, 300)),
                    LayoutRect::new((500, 300), (250, 300)),
                    LayoutRect::new((750, 300), (250, 300)),
                ],
            ),
            (
                MasterPosition::Top,
                vec![
                    LayoutRect::new((0, 0), (1000, 300)),
                    LayoutRect::new((500, 300), (500, 300)),
                    LayoutRect::new((0, 300), (500, 150)),
                    LayoutRect::new((0, 450), (500, 150)),
                ],
            ),
            (
                MasterPosition::Right,
                vec![
                    LayoutRect::new((500, 0), (500, 600)),
                    LayoutRect::new((0, 300), (500, 300)),
                    LayoutRect::new((250, 0), (250, 300)),
                    LayoutRect::new((0, 0), (250, 300)),
                ],
            ),
            (
                MasterPosition::Bottom,
                vec![
                    LayoutRect::new((0, 300), (1000, 300)),
                    LayoutRect::new((0, 0), (500, 300)),
                    LayoutRect::new((500, 150), (500, 150)),
                    LayoutRect::new((500, 0), (500, 150)),
                ],
            ),
        ];

        for (position, expected) in cases {
            assert_eq!(
                dwindle(
                    bounds,
                    4,
                    MasterRatio::default(),
                    position,
                    LayoutGaps::default(),
                ),
                expected,
            );
        }

        assert_eq!(
            dwindle_weighted(
                bounds,
                4,
                MasterRatio::default(),
                MasterPosition::Left,
                LayoutGaps::default(),
                &[MasterRatio::new(60), MasterRatio::new(40)],
            ),
            vec![
                LayoutRect::new((0, 0), (500, 600)),
                LayoutRect::new((500, 0), (500, 360)),
                LayoutRect::new((500, 360), (200, 240)),
                LayoutRect::new((700, 360), (300, 240)),
            ]
        );
    }

    #[test]
    fn constrained_partitions_stay_bounded_and_non_overlapping() {
        for bounds in [
            LayoutRect::new((0, 0), (1, 1)),
            LayoutRect::new((-5, 7), (3, 2)),
            LayoutRect::new((10, 20), (800, 600)),
        ] {
            assert!(
                master_stack(
                    bounds,
                    0,
                    MasterRatio::default(),
                    MasterPosition::Left,
                    MasterCount::ONE,
                    LayoutGaps::uniform(8, 8, false)
                )
                .is_empty()
            );
            for count in 1..=8 {
                let tiles = master_stack(
                    bounds,
                    count,
                    MasterRatio::default(),
                    MasterPosition::Left,
                    MasterCount::ONE,
                    LayoutGaps::uniform(8, 8, false),
                );
                assert_eq!(tiles.len(), count);
                assert!(tiles.iter().all(|tile| within(*tile, bounds)));
                for (index, tile) in tiles.iter().enumerate() {
                    assert!(
                        tiles[index + 1..]
                            .iter()
                            .all(|other| !overlaps(*tile, *other))
                    );
                }
                for position in [
                    MasterPosition::Left,
                    MasterPosition::Top,
                    MasterPosition::Right,
                    MasterPosition::Bottom,
                ] {
                    let tiles = dwindle(
                        bounds,
                        count,
                        MasterRatio::default(),
                        position,
                        LayoutGaps::uniform(8, 8, false),
                    );
                    assert_eq!(tiles.len(), count);
                    assert!(tiles.iter().all(|tile| within(*tile, bounds)));
                    for (index, tile) in tiles.iter().enumerate() {
                        assert!(
                            tiles[index + 1..]
                                .iter()
                                .all(|other| !overlaps(*tile, *other))
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn master_ratio_stays_safe_and_changes_only_the_split_axis() {
        let bounds = LayoutRect::new((10, 20), (1000, 600));
        let mut ratio = MasterRatio::default();
        assert!(ratio.adjust(true));
        let tiles = master_stack(
            bounds,
            3,
            ratio,
            MasterPosition::Left,
            MasterCount::ONE,
            LayoutGaps::default(),
        );
        assert_eq!(tiles[0], LayoutRect::new((10, 20), (550, 600)));
        assert_eq!(tiles[1], LayoutRect::new((560, 20), (450, 300)));
        assert_eq!(tiles[2], LayoutRect::new((560, 320), (450, 300)));

        while ratio.adjust(true) {}
        assert!(!ratio.adjust(true));
        assert_eq!(
            master_stack(
                bounds,
                2,
                ratio,
                MasterPosition::Left,
                MasterCount::ONE,
                LayoutGaps::default(),
            )[0],
            LayoutRect::new((10, 20), (900, 600))
        );

        while ratio.adjust(false) {}
        assert!(!ratio.adjust(false));
        assert_eq!(
            master_stack(
                bounds,
                2,
                ratio,
                MasterPosition::Left,
                MasterCount::ONE,
                LayoutGaps::default(),
            )[0],
            LayoutRect::new((10, 20), (100, 600))
        );
    }

    #[test]
    fn gaps_inset_partition_and_distribute_remainders_exactly() {
        let bounds = LayoutRect::new((10, 20), (801, 601));
        let gaps = LayoutGaps::uniform(8, 8, false);
        let tiles = master_stack(
            bounds,
            4,
            MasterRatio::default(),
            MasterPosition::Left,
            MasterCount::ONE,
            gaps,
        );

        assert_eq!(tiles[0], LayoutRect::new((18, 28), (388, 585)));
        assert_eq!(tiles[1], LayoutRect::new((414, 28), (389, 190)));
        assert_eq!(tiles[2], LayoutRect::new((414, 226), (389, 190)));
        assert_eq!(tiles[3], LayoutRect::new((414, 424), (389, 189)));
        assert_eq!(
            tiles[3].location.1.saturating_add(tiles[3].size.1),
            bounds.location.1 + bounds.size.1 - 8
        );

        assert_eq!(
            master_stack(
                bounds,
                1,
                MasterRatio::default(),
                MasterPosition::Left,
                MasterCount::ONE,
                LayoutGaps::uniform(8, 8, true)
            ),
            vec![bounds]
        );
        assert_eq!(
            master_stack(
                bounds,
                1,
                MasterRatio::default(),
                MasterPosition::Left,
                MasterCount::ONE,
                gaps,
            ),
            vec![LayoutRect::new((18, 28), (785, 585))]
        );
    }

    #[test]
    fn master_positions_rotate_the_split_without_changing_tile_order() {
        let bounds = LayoutRect::new((10, 20), (800, 600));
        let expected = [
            (
                MasterPosition::Left,
                [
                    LayoutRect::new((10, 20), (400, 600)),
                    LayoutRect::new((410, 20), (400, 300)),
                    LayoutRect::new((410, 320), (400, 300)),
                ],
            ),
            (
                MasterPosition::Top,
                [
                    LayoutRect::new((10, 20), (800, 300)),
                    LayoutRect::new((10, 320), (400, 300)),
                    LayoutRect::new((410, 320), (400, 300)),
                ],
            ),
            (
                MasterPosition::Right,
                [
                    LayoutRect::new((410, 20), (400, 600)),
                    LayoutRect::new((10, 20), (400, 300)),
                    LayoutRect::new((10, 320), (400, 300)),
                ],
            ),
            (
                MasterPosition::Bottom,
                [
                    LayoutRect::new((10, 320), (800, 300)),
                    LayoutRect::new((10, 20), (400, 300)),
                    LayoutRect::new((410, 20), (400, 300)),
                ],
            ),
        ];

        for (position, expected) in expected {
            assert_eq!(
                master_stack(
                    bounds,
                    3,
                    MasterRatio::default(),
                    position,
                    MasterCount::ONE,
                    LayoutGaps::default(),
                ),
                expected
            );
        }
    }

    fn within(rect: LayoutRect, bounds: LayoutRect) -> bool {
        rect.size.0 >= 0
            && rect.size.1 >= 0
            && rect.location.0 >= bounds.location.0
            && rect.location.1 >= bounds.location.1
            && rect.location.0.saturating_add(rect.size.0)
                <= bounds.location.0.saturating_add(bounds.size.0)
            && rect.location.1.saturating_add(rect.size.1)
                <= bounds.location.1.saturating_add(bounds.size.1)
    }

    fn overlaps(first: LayoutRect, second: LayoutRect) -> bool {
        first.size.0 > 0
            && first.size.1 > 0
            && second.size.0 > 0
            && second.size.1 > 0
            && first.location.0 < second.location.0.saturating_add(second.size.0)
            && second.location.0 < first.location.0.saturating_add(first.size.0)
            && first.location.1 < second.location.1.saturating_add(second.size.1)
            && second.location.1 < first.location.1.saturating_add(first.size.1)
    }
}
