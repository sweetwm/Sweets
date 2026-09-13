use sweets_config::{ColumnWidth, NarrowStrip, ScrollingConfig, SingleColumn};

use super::{Strip, StripColumn};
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
        .map(|width| StripColumn {
            members: 1,
            width: *width,
        })
        .collect::<Vec<_>>();
    Strip::new(
        BOUNDS,
        LayoutGaps::new(inner, LayoutEdges::uniform(0), false),
        &columns,
        ScrollingConfig::default(),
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
fn only_an_overflowing_strip_honours_the_requested_viewport() {
    let third = ColumnWidth::Proportion(3_333);
    let fitting = Strip::new(
        BOUNDS,
        LayoutGaps::default(),
        &[StripColumn {
            members: 1,
            width: third,
        }; 2],
        policy(SingleColumn::Fill, NarrowStrip::Center),
    )
    .unwrap_or_else(|| panic!("resolves"));
    assert_eq!(fitting.place(400), -(1000 - fitting.extent()) / 2);

    let lone = |single| {
        Strip::new(
            BOUNDS,
            LayoutGaps::default(),
            &[StripColumn {
                members: 1,
                width: third,
            }],
            policy(single, NarrowStrip::Start),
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
