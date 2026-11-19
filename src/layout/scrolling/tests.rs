use sweets_config::{
    ColumnWidth, CycleDirection, NarrowStrip, ScrollingConfig, ScrollingFocus, SingleColumn,
    StripDirection,
};

use super::{
    ShownColumn, Strip, StripColumn, StripDrop, StripEdge, StripMember, StripWidth, WidthBounds,
    classify_drop, compensated_viewport, dragged_width, expanded_width, next_preset,
    proportion_for,
};
use crate::layout::{LayoutEdges, LayoutGaps, LayoutRect};

const BOUNDS: LayoutRect = LayoutRect {
    location: (100, 50),
    size: (1000, 600),
};

fn policy(single: SingleColumn, narrow: NarrowStrip) -> ScrollingConfig {
    ScrollingConfig::new(ColumnWidth::default(), single, narrow)
}

fn strip(widths: &[ColumnWidth], inner: i32) -> Strip {
    let columns = widths
        .iter()
        .map(|width| StripColumn::single(*width))
        .collect::<Vec<_>>();
    Strip::new(
        BOUNDS,
        LayoutGaps::new(inner, LayoutEdges::uniform(0), false),
        &columns,
        ScrollingConfig::default(),
        StripDirection::Right,
    )
    .unwrap_or_else(|| panic!("a strip with columns resolves"))
}

#[test]
fn proportional_columns_fill_the_lane_exactly_with_gaps() {
    for count in 1..=5_u16 {
        let share = ColumnWidth::Proportion(ColumnWidth::PROPORTION_DENOMINATOR / count);
        let columns = vec![share; usize::from(count) + 1];
        let strip = strip(&columns, 10);
        let last = usize::from(count) - 1;
        let visible_end = strip.start(last).unwrap_or_default() + strip.slots(0)[last].size.0;
        let short = i32::from(count);
        assert!(
            (1000 - short..=1000).contains(&visible_end),
            "{count}: {visible_end}"
        );
    }
}

#[test]
fn a_reveal_shows_the_column_whole_and_moves_nothing_already_shown() {
    let half = ColumnWidth::Proportion(5_000);
    let strip = strip(&[half; 6], 0);
    for viewport in [0, 250, 500, 1000, 2000] {
        for column in 0..strip.len() {
            let revealed = strip.reveal_fit(viewport, column);
            let start = strip.start(column).unwrap_or_default();
            assert!(start >= revealed && start + 500 <= revealed + strip.span());
            if start >= viewport && start + 500 <= viewport + strip.span() {
                assert_eq!(revealed, viewport, "a shown column moved the view");
            }
        }
    }
    assert_eq!(strip.reveal_fit(0, 2), 500);
    assert_eq!(strip.reveal_fit(2000, 1), 500);
}

#[test]
fn centering_whole_columns_excludes_clipped_neighbors_and_falls_back_to_focus() {
    let strip = strip(&[ColumnWidth::Fixed(270); 6], 10);
    // Columns 1–3 fit whole, with a clipped neighbor on each side.
    assert_eq!(strip.center_visible(240, 2), 195);
    // Column 4 is clipped, so center that column on its own.
    assert_eq!(strip.center_visible(240, 4), 755);
    // At the start, centering must stop at the strip edge.
    assert_eq!(strip.place(strip.center_visible(0, 1)), 0);
}

#[test]
fn strip_steps_use_strict_leading_edges_and_clamp_at_partial_end() {
    let strip = strip(&[ColumnWidth::Fixed(370); 5], 10);
    let step = |viewport, direction| strip.place(strip.step_start(viewport, direction));
    assert_eq!(step(379, CycleDirection::Next), 380);
    assert_eq!(step(380, CycleDirection::Next), 760);
    assert_eq!(step(380, CycleDirection::Previous), 0);
    assert_eq!(step(760, CycleDirection::Next), 890);
    assert_eq!(step(890, CycleDirection::Previous), 760);
}

#[test]
fn only_an_overflowing_strip_honours_the_requested_viewport() {
    let third = ColumnWidth::Proportion(3_333);
    let fitting = Strip::new(
        BOUNDS,
        LayoutGaps::default(),
        &[StripColumn::single(third), StripColumn::single(third)],
        policy(SingleColumn::Fill, NarrowStrip::Center),
        StripDirection::Right,
    )
    .unwrap_or_else(|| panic!("resolves"));
    assert_eq!(fitting.place(400), -(1000 - fitting.extent()) / 2);

    let lone = |single| {
        Strip::new(
            BOUNDS,
            LayoutGaps::default(),
            &[StripColumn::single(third)],
            policy(single, NarrowStrip::Start),
            StripDirection::Right,
        )
        .unwrap_or_else(|| panic!("resolves"))
    };
    assert_eq!(lone(SingleColumn::Fill).slots(0)[0].size.0, 1000);
    assert_eq!(lone(SingleColumn::Center).place(0), -333);
    assert_eq!(lone(SingleColumn::Start).place(-50), 0);

    let overflowing = strip(&[ColumnWidth::Proportion(5_000); 3], 0);
    assert_eq!(overflowing.place(-20), 0);
    assert_eq!(overflowing.place(9_000), 500);
    assert_eq!(overflowing.place(250), 250);
}

#[test]
fn every_column_has_a_slot_including_those_outside_the_lane() {
    let strip = strip(&[ColumnWidth::Fixed(600); 3], 20);
    let slots = strip.slots(620);
    assert_eq!(
        slots,
        vec![
            LayoutRect::new((-520, 50), (600, 600)),
            LayoutRect::new((100, 50), (600, 600)),
            LayoutRect::new((720, 50), (600, 600)),
        ]
    );
    assert_eq!(strip.column_at(-5), 0);
    assert_eq!(strip.column_at(605), 0);
    assert_eq!(strip.column_at(625), 1);
    assert_eq!(strip.column_at(99_999), 2);
}

#[test]
fn a_preset_cycle_starts_from_the_nearest_width_and_skips_equal_ones() {
    let presets = [333, 500, 667, 1000];
    assert_eq!(next_preset(500, &presets, CycleDirection::Next), Some(2));
    assert_eq!(
        next_preset(500, &presets, CycleDirection::Previous),
        Some(0)
    );
    // off-preset widths walk on from the preset they are closest to
    assert_eq!(next_preset(640, &presets, CycleDirection::Next), Some(3));
    assert_eq!(next_preset(1000, &presets, CycleDirection::Next), Some(0));
    assert_eq!(
        next_preset(333, &presets, CycleDirection::Previous),
        Some(3)
    );
    // a pixel preset wider than the lane resolves like 1.0 and is stepped over
    let clamped = [500, 1000, 1000];
    assert_eq!(next_preset(1000, &clamped, CycleDirection::Next), Some(0));
    assert_eq!(next_preset(1000, &[1000, 1000], CycleDirection::Next), None);
}

#[test]
fn expanding_takes_exactly_the_lane_the_other_whole_columns_leave() {
    let strip = strip(
        &[
            ColumnWidth::Fixed(300),
            ColumnWidth::Fixed(200),
            ColumnWidth::Fixed(250),
            ColumnWidth::Fixed(560),
        ],
        10,
    );
    // from column 1 the view shows 1 and 2 whole and 3 in part
    let viewport = strip.start(1).unwrap_or_default();
    assert_eq!(expanded_width(&strip, viewport, 2), Some((1000 - 210, 1)));
    // a partly shown column is not counted, and the view starts at the first whole one
    assert_eq!(expanded_width(&strip, 0, 0), Some((1000 - 210 - 260, 0)));
    // column 3 is already wider than what 1 and 2 would leave it
    assert_eq!(expanded_width(&strip, viewport, 3), None);
    // alone in the view it takes the whole lane, and once it has that it stays
    let wide = strip_of(&[ColumnWidth::Fixed(900), ColumnWidth::Fixed(900)]);
    assert_eq!(expanded_width(&wide, 0, 0), Some((1000, 0)));
    let full = strip_of(&[ColumnWidth::Fixed(1000), ColumnWidth::Fixed(900)]);
    assert_eq!(expanded_width(&full, 0, 0), None);
}

#[test]
fn member_minimums_are_honoured_while_they_fit_and_widths_clamp_to_hints() {
    let column = |minimums: &[i32]| StripColumn {
        width: StripWidth::Configured(ColumnWidth::Fixed(400)),
        bounds: WidthBounds {
            minimum: 450,
            maximum: Some(420),
        },
        members: minimums
            .iter()
            .map(|minimum| StripMember {
                weight: 1_000,
                minimum_height: *minimum,
            })
            .collect(),
    };
    let heights = |minimums: &[i32]| {
        let strip = Strip::new(
            BOUNDS,
            LayoutGaps::default(),
            &[column(minimums), column(&[0])],
            ScrollingConfig::default(),
            StripDirection::Right,
        )
        .unwrap_or_else(|| panic!("resolves"));
        // the maximum wins over a larger minimum
        assert_eq!(strip.width(0), Some(420));
        let (heights, fits) = strip.heights();
        (heights[0].clone(), fits)
    };
    assert_eq!(heights(&[0, 0, 0]), (vec![200, 200, 200], true));
    let (raised, fits) = heights(&[0, 350, 0]);
    assert!(fits);
    assert_eq!(raised[1], 350);
    assert_eq!(raised.iter().sum::<i32>(), 600);
    assert_eq!(heights(&[400, 400, 0]), (vec![200, 200, 200], false));
}

#[test]
fn a_proportion_written_for_a_width_resolves_back_to_it() {
    for span in [997, 1000, 1920, 3840] {
        for inner in [0, 8, 24] {
            for pixels in [span / 10, 333, span / 2, span - 1, span] {
                let width = proportion_for(pixels, span, inner);
                let back = super::resolve_width(StripWidth::Configured(width), span, inner);
                assert!(
                    (pixels..=pixels + 1).contains(&back),
                    "{span} {inner} {pixels}: {back}"
                );
            }
        }
    }
}

fn strip_of(widths: &[ColumnWidth]) -> Strip {
    strip(widths, 0)
}

#[test]
fn centering_puts_a_column_in_the_middle_and_gives_up_on_a_wide_one() {
    let half = ColumnWidth::Proportion(5_000);
    let strip = strip(&[half; 6], 0);
    for viewport in [0, 250, 1000, 2000] {
        for column in 0..strip.len() {
            let start = strip.start(column).unwrap_or_default();
            let centered = strip.reveal(viewport, column, ScrollingFocus::Center, None);
            assert_eq!(centered, start - 250, "column {column} from {viewport}");
        }
    }
    // a column at least as wide as the lane has nothing to centre in
    let wide = self::strip(&[ColumnWidth::Proportion(10_000); 3], 0);
    for column in 0..wide.len() {
        assert_eq!(
            wide.reveal(0, column, ScrollingFocus::Center, None),
            wide.start(column).unwrap_or_default()
        );
    }
}

#[test]
fn on_overflow_fits_while_the_anchor_and_the_target_share_the_lane() {
    let half = ColumnWidth::Proportion(5_000);
    let strip = strip(&[half; 6], 0);
    let overflow = |viewport, anchor, column| {
        strip.reveal(viewport, column, ScrollingFocus::CenterOnOverflow, anchor)
    };
    // neighbour of the anchor fits beside it, view does not move
    assert_eq!(overflow(0, Some(0), 1), 0);
    assert_eq!(overflow(0, Some(1), 0), 0);
    // two columns apart cannot be shown together, target is centred
    assert_ne!(overflow(0, Some(0), 2), strip.reveal_fit(0, 2));
    assert_eq!(
        overflow(0, Some(0), 2),
        strip.reveal(0, 2, ScrollingFocus::Center, None)
    );
    // with nothing to compare against
    assert_eq!(overflow(0, None, 2), strip.reveal_fit(0, 2));
}

fn shown(span: (i32, i32), drawn: (i32, i32), members: &[(i32, i32)]) -> ShownColumn {
    ShownColumn {
        span,
        drawn: Some(drawn),
        members: members.to_vec(),
    }
}

#[test]
fn a_drop_joins_a_column_through_its_middle_and_starts_one_at_its_edges() {
    let stacked = [(0, 300), (300, 600)];
    let columns = [
        shown((0, 480), (0, 480), &[(0, 600)]),
        shown((520, 1000), (520, 1000), &stacked),
        // peeking: only 100 of its 500 pixels are drawn
        shown((1040, 1540), (1040, 1140), &[(0, 600)]),
    ];
    let at = |x: f64, y: f64| classify_drop(&columns, (x, y));
    assert_eq!(at(100.0, 50.0), StripDrop::Column(0));
    assert_eq!(
        at(240.0, 50.0),
        StripDrop::Join {
            column: 0,
            member: 0
        }
    );
    assert_eq!(
        at(240.0, 550.0),
        StripDrop::Join {
            column: 0,
            member: 1
        }
    );
    assert_eq!(at(400.0, 50.0), StripDrop::Column(1));
    // above or below the member the pointer is over, split at its middle
    assert_eq!(
        at(760.0, 100.0),
        StripDrop::Join {
            column: 1,
            member: 0
        }
    );
    assert_eq!(
        at(760.0, 200.0),
        StripDrop::Join {
            column: 1,
            member: 1
        }
    );
    assert_eq!(
        at(760.0, 590.0),
        StripDrop::Join {
            column: 1,
            member: 2
        }
    );
    assert_eq!(at(950.0, 100.0), StripDrop::Column(2));
    // the bands of a peeking column are shares of what is drawn
    assert_eq!(at(1060.0, 100.0), StripDrop::Column(2));
    assert_eq!(
        at(1090.0, 100.0),
        StripDrop::Join {
            column: 2,
            member: 0
        }
    );
    assert_eq!(at(1135.0, 100.0), StripDrop::Column(3));
    // a gap or the space past the strip is the nearest column boundary
    assert_eq!(at(500.0, 100.0), StripDrop::Column(1));
    assert_eq!(at(1020.0, 100.0), StripDrop::Column(2));
    assert_eq!(at(1900.0, 100.0), StripDrop::Column(3));
    assert_eq!(classify_drop(&[], (10.0, 10.0)), StripDrop::Column(0));
}

/// strip coordinate of each column edge on screen after resizing `column`
fn screen_edges(strip: &Strip, column: usize, width: i32, viewport: i32) -> (i32, i32) {
    let columns = (0..strip.len())
        .map(|index| {
            let pixels = if index == column {
                width
            } else {
                strip.width(index).unwrap_or_default()
            };
            StripColumn::single(ColumnWidth::Fixed(u16::try_from(pixels).unwrap_or(0)))
        })
        .collect::<Vec<_>>();
    let resized = Strip::new(
        BOUNDS,
        LayoutGaps::default(),
        &columns,
        ScrollingConfig::default(),
        StripDirection::Right,
    )
    .unwrap_or_else(|| panic!("a strip with columns resolves"));
    let slot = resized.slots(resized.place(viewport))[column];
    (slot.location.0, slot.location.0 + slot.size.0)
}

#[test]
fn a_dragged_edge_moves_and_the_opposite_one_stays_where_it_was() {
    let strip = strip(&[ColumnWidth::Proportion(5_000); 4], 0);
    let viewport = 500;
    for column in [1, 2] {
        let before = screen_edges(&strip, column, 500, viewport);
        for delta in (-300..=300).step_by(50) {
            for edge in [StripEdge::Leading, StripEdge::Trailing] {
                let width = dragged_width(&strip, column, edge, 500, viewport, delta)
                    .unwrap_or_else(|| panic!("a column resolves a width"));
                let moved = compensated_viewport(edge, viewport, 500, width);
                let after = screen_edges(&strip, column, width, moved);
                match edge {
                    StripEdge::Leading => {
                        assert_eq!(after.1, before.1, "{column} {delta}: trailing edge moved");
                        assert_eq!(after.0, before.0 + delta, "{column} {delta}: leading edge");
                    }
                    StripEdge::Trailing => {
                        assert_eq!(after.0, before.0, "{column} {delta}: leading edge moved");
                        assert_eq!(after.1, before.1 + delta, "{column} {delta}: trailing edge");
                    }
                }
            }
        }
    }
}

#[test]
fn a_leading_edge_at_the_strip_start_clamps_the_width_instead_of_the_view() {
    let strip = strip(&[ColumnWidth::Proportion(5_000); 4], 0);
    // first column sits at the start, shrinking it has nowhere to move the view
    assert_eq!(
        dragged_width(&strip, 0, StripEdge::Leading, 500, 0, 200),
        Some(500)
    );
    assert_eq!(
        dragged_width(&strip, 1, StripEdge::Leading, 500, 700, 300),
        Some(200)
    );
    assert_eq!(
        dragged_width(&strip, 1, StripEdge::Leading, 500, 200, 300),
        Some(300)
    );
    assert_eq!(
        dragged_width(&strip, 1, StripEdge::Leading, 500, 100, 300),
        Some(400)
    );
    // growing never needs room
    assert_eq!(
        dragged_width(&strip, 0, StripEdge::Leading, 500, 0, -200),
        Some(700)
    );
}

fn oriented(slot: LayoutRect, lane: LayoutRect, direction: StripDirection) -> LayoutRect {
    let along = slot.location.0 - lane.location.0;
    let across = slot.location.1 - lane.location.1;
    let (width, height) = slot.size;
    let mirrored = lane.size.0 - along - width;
    match direction {
        StripDirection::Right => slot,
        StripDirection::Left => LayoutRect::new(
            (lane.location.0 + mirrored, slot.location.1),
            (width, height),
        ),
        StripDirection::Down => LayoutRect::new(
            (lane.location.1 + across, lane.location.0 + along),
            (height, width),
        ),
        StripDirection::Up => LayoutRect::new(
            (lane.location.1 + across, lane.location.0 + mirrored),
            (height, width),
        ),
    }
}

#[test]
fn every_direction_lays_out_the_same_strip_rotated_onto_its_axis() {
    let mut stacked = StripColumn::single(ColumnWidth::Proportion(3_000));
    stacked.members.push(StripMember {
        weight: 0,
        minimum_height: 0,
    });
    let columns = [
        StripColumn::single(ColumnWidth::Proportion(5_000)),
        stacked,
        StripColumn::single(ColumnWidth::Fixed(420)),
        StripColumn::single(ColumnWidth::Proportion(6_000)),
    ];
    let gaps = LayoutGaps::new(10, LayoutEdges::uniform(20), false);
    let lane = LayoutRect::new((120, 70), (960, 560));
    let resolve = |direction: StripDirection| {
        let bounds = if direction.horizontal() {
            BOUNDS
        } else {
            LayoutRect::new((50, 100), (600, 1000))
        };
        Strip::new(
            bounds,
            gaps,
            &columns,
            ScrollingConfig::default(),
            direction,
        )
        .unwrap_or_else(|| panic!("a {direction:?} strip resolves"))
    };
    let right = resolve(StripDirection::Right);
    for direction in [
        StripDirection::Right,
        StripDirection::Left,
        StripDirection::Down,
        StripDirection::Up,
    ] {
        let strip = resolve(direction);
        assert_eq!(strip.span(), right.span(), "{direction:?}");
        assert_eq!(strip.extent(), right.extent(), "{direction:?}");
        for requested in [0, 300, 10_000] {
            let viewport = strip.place(requested);
            assert_eq!(viewport, right.place(requested), "{direction:?}");
            let expected = right
                .slots(viewport)
                .into_iter()
                .map(|slot| oriented(slot, lane, direction))
                .collect::<Vec<_>>();
            assert_eq!(
                strip.slots(viewport),
                expected,
                "{direction:?} at {viewport}"
            );
            // a point in strip order lands where the right strip's does
            let slot = strip.slots(viewport)[1];
            let centre = (
                f64::from(slot.location.0) + f64::from(slot.size.0) / 2.0,
                f64::from(slot.location.1) + f64::from(slot.size.1) / 2.0,
            );
            let axes = strip.axes();
            let (along, _) = axes.point(centre);
            let span = axes.along_span(slot);
            assert!(
                f64::from(span.0) < along && along < f64::from(span.1),
                "{direction:?}: {along} outside {span:?}"
            );
        }
    }
}
