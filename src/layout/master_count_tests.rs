use super::{
    LayoutGaps, LayoutRect, MasterCount, MasterPosition, MasterRatio, centered_weighted, deck,
    master_stack, master_stack_weighted,
};

const POSITIONS: [MasterPosition; 4] = [
    MasterPosition::Left,
    MasterPosition::Top,
    MasterPosition::Right,
    MasterPosition::Bottom,
];

fn area(rect: LayoutRect) -> i64 {
    i64::from(rect.size.0) * i64::from(rect.size.1)
}

fn overlaps(first: LayoutRect, second: LayoutRect) -> bool {
    first.location.0 < second.location.0 + second.size.0
        && second.location.0 < first.location.0 + first.size.0
        && first.location.1 < second.location.1 + second.size.1
        && second.location.1 < first.location.1 + first.size.1
}

fn within(tile: LayoutRect, bounds: LayoutRect) -> bool {
    tile.location.0 >= bounds.location.0
        && tile.location.1 >= bounds.location.1
        && tile.location.0 + tile.size.0 <= bounds.location.0 + bounds.size.0
        && tile.location.1 + tile.size.1 <= bounds.location.1 + bounds.size.1
}

/// every slot is inside the bounds, none overlap, and with no gaps they cover it
fn assert_partition(tiles: &[LayoutRect], bounds: LayoutRect, context: &str) {
    for (index, tile) in tiles.iter().enumerate() {
        assert!(
            within(*tile, bounds),
            "{context}: {tile:?} leaves {bounds:?}"
        );
        assert!(
            tile.size.0 > 0 && tile.size.1 > 0,
            "{context}: empty {tile:?}"
        );
        for other in &tiles[index + 1..] {
            assert!(
                !overlaps(*tile, *other),
                "{context}: {tile:?} overlaps {other:?}"
            );
        }
    }
    assert_eq!(
        tiles.iter().copied().map(area).sum::<i64>(),
        area(bounds),
        "{context}: slots leave part of the area uncovered"
    );
}

#[test]
fn master_areas_partition_the_output_at_every_count_and_side() {
    let bounds = LayoutRect::new((10, 20), (1201, 803));
    for position in POSITIONS {
        for masters in 1..=4 {
            let count = MasterCount::new(masters);
            for views in 1..=7 {
                let context = format!("{position:?} masters={masters} views={views}");
                let weights = (1..=views).map(|weight| weight * 100).collect::<Vec<u32>>();
                let tiles = master_stack_weighted(
                    bounds,
                    views as usize,
                    MasterRatio::default(),
                    position,
                    count,
                    LayoutGaps::default(),
                    &weights,
                );
                assert_eq!(tiles.len(), views as usize, "{context}");
                assert_partition(&tiles, bounds, &format!("tile {context}"));

                let tiles = centered_weighted(
                    bounds,
                    views as usize,
                    MasterRatio::default(),
                    position,
                    count,
                    LayoutGaps::default(),
                    &weights,
                );
                assert_eq!(tiles.len(), views as usize, "{context}");
                assert_partition(&tiles, bounds, &format!("centered {context}"));

                // deck shares one stack slot, so only its drawn slots partition
                let tiles = deck(
                    bounds,
                    views as usize,
                    MasterRatio::default(),
                    position,
                    count,
                    LayoutGaps::default(),
                );
                let drawn = count.effective(views as usize).saturating_add(1);
                let drawn = &tiles[..drawn.min(tiles.len())];
                assert_partition(drawn, bounds, &format!("deck {context}"));
                assert!(
                    tiles[drawn.len()..]
                        .iter()
                        .all(|tile| drawn.last() == Some(tile))
                );
            }
        }
    }
}

#[test]
fn two_masters_share_the_master_side_along_the_stack_axis() {
    let bounds = LayoutRect::new((0, 0), (1000, 600));
    let tiles = master_stack(
        bounds,
        3,
        MasterRatio::default(),
        MasterPosition::Left,
        MasterCount::new(2),
        LayoutGaps::default(),
    );
    assert_eq!(
        tiles,
        vec![
            LayoutRect::new((0, 0), (500, 300)),
            LayoutRect::new((0, 300), (500, 300)),
            LayoutRect::new((500, 0), (500, 600)),
        ]
    );

    let tiles = master_stack(
        bounds,
        3,
        MasterRatio::default(),
        MasterPosition::Bottom,
        MasterCount::new(2),
        LayoutGaps::default(),
    );
    assert_eq!(
        tiles,
        vec![
            LayoutRect::new((0, 300), (500, 300)),
            LayoutRect::new((500, 300), (500, 300)),
            LayoutRect::new((0, 0), (1000, 300)),
        ]
    );
}

#[test]
fn a_count_above_the_windows_leaves_no_empty_master_slot() {
    let bounds = LayoutRect::new((0, 0), (900, 600));
    let gaps = LayoutGaps::uniform(8, 8, false);
    let tiles = master_stack(
        bounds,
        3,
        MasterRatio::default(),
        MasterPosition::Left,
        MasterCount::new(5),
        gaps,
    );
    // every window is a master, so the master area takes the whole width
    assert_eq!(
        tiles,
        vec![
            LayoutRect::new((8, 8), (884, 190)),
            LayoutRect::new((8, 206), (884, 189)),
            LayoutRect::new((8, 403), (884, 189)),
        ]
    );
}

#[test]
fn centered_keeps_its_masters_in_the_middle_column() {
    let bounds = LayoutRect::new((0, 0), (1200, 800));
    let tiles = centered_weighted(
        bounds,
        4,
        MasterRatio::default(),
        MasterPosition::Left,
        MasterCount::new(2),
        LayoutGaps::default(),
        &[],
    );
    assert_eq!(
        tiles,
        vec![
            LayoutRect::new((300, 0), (600, 400)),
            LayoutRect::new((300, 400), (600, 400)),
            LayoutRect::new((900, 0), (300, 800)),
            LayoutRect::new((0, 0), (300, 800)),
        ]
    );
}
