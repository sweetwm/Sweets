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
pub(crate) struct LayoutGaps {
    inner: i32,
    outer: i32,
    smart: bool,
}

impl LayoutGaps {
    pub(crate) fn new(inner: i32, outer: i32, smart: bool) -> Self {
        Self {
            inner: inner.max(0),
            outer: outer.max(0),
            smart,
        }
    }

    pub(crate) fn from_config(config: &sweets_config::GapsConfig) -> Self {
        Self::new(
            i32::from(config.inner()),
            i32::from(config.outer()),
            config.smart(),
        )
    }

    pub(crate) fn maximize_bounds(self, bounds: LayoutRect) -> LayoutRect {
        bounds.inset(self.outer)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MasterRatio(u8);

impl MasterRatio {
    const MIN: u8 = 10;
    const MAX: u8 = 90;
    const STEP: i8 = 5;

    pub(crate) fn new(percent: u8) -> Self {
        Self(percent.clamp(Self::MIN, Self::MAX))
    }

    pub(crate) fn adjust(&mut self, grow: bool) -> bool {
        let delta = if grow { Self::STEP } else { -Self::STEP };
        let next = i16::from(self.0)
            .saturating_add(i16::from(delta))
            .clamp(i16::from(Self::MIN), i16::from(Self::MAX)) as u8;
        if next == self.0 {
            return false;
        }
        self.0 = next;
        true
    }
}

impl Default for MasterRatio {
    fn default() -> Self {
        Self(50)
    }
}

pub(crate) fn master_stack(
    bounds: LayoutRect,
    view_count: usize,
    master_ratio: MasterRatio,
    gaps: LayoutGaps,
) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let outer = effective_outer_gap(gaps, view_count, width, height);
    let tiled_bounds = LayoutRect::new(
        (
            bounds.location.0.saturating_add(outer),
            bounds.location.1.saturating_add(outer),
        ),
        (
            width.saturating_sub(outer.saturating_mul(2)),
            height.saturating_sub(outer.saturating_mul(2)),
        ),
    );
    if view_count == 1 {
        return vec![tiled_bounds];
    }

    let width = tiled_bounds.size.0;
    let height = tiled_bounds.size.1;
    let column_gap = bounded_inner_gap(width, 2, gaps.inner);
    let column_width = width.saturating_sub(column_gap);
    let master_width = if column_width <= 1 {
        column_width
    } else {
        i32::try_from(i64::from(column_width).saturating_mul(i64::from(master_ratio.0)) / 100)
            .unwrap_or(i32::MAX)
            .clamp(1, column_width - 1)
    };
    let stack_width = column_width.saturating_sub(master_width);
    let stack_count = view_count - 1;
    let row_gap = bounded_inner_gap(height, stack_count, gaps.inner);
    let stack_count_i64 = i64::try_from(stack_count).unwrap_or(i64::MAX);
    let total_row_gaps = i64::from(row_gap)
        .saturating_mul(i64::try_from(stack_count.saturating_sub(1)).unwrap_or(i64::MAX));
    let height_i64 = i64::from(height).saturating_sub(total_row_gaps);
    let base_height = height_i64 / stack_count_i64;
    let extra_height = height_i64 % stack_count_i64;
    let stack_x = tiled_bounds
        .location
        .0
        .saturating_add(master_width)
        .saturating_add(column_gap);
    let mut stack_y = tiled_bounds.location.1;
    let mut tiles = Vec::with_capacity(view_count);

    tiles.push(LayoutRect::new(
        tiled_bounds.location,
        (master_width, height),
    ));
    for index in 0..stack_count {
        let index_i64 = i64::try_from(index).unwrap_or(i64::MAX);
        let tile_height_i64 = base_height + i64::from(index_i64 < extra_height);
        let tile_height = i32::try_from(tile_height_i64).unwrap_or(i32::MAX);
        tiles.push(LayoutRect::new(
            (stack_x, stack_y),
            (stack_width, tile_height),
        ));
        stack_y = stack_y.saturating_add(tile_height).saturating_add(row_gap);
    }

    tiles
}

fn effective_outer_gap(gaps: LayoutGaps, view_count: usize, width: i32, height: i32) -> i32 {
    if gaps.smart && view_count == 1 {
        return 0;
    }
    let shortest = width.min(height);
    gaps.outer.min(shortest.saturating_sub(1) / 2)
}

fn bounded_inner_gap(span: i32, partition_count: usize, requested: i32) -> i32 {
    if partition_count <= 1 || span <= 0 {
        return 0;
    }
    let partitions = i32::try_from(partition_count).unwrap_or(i32::MAX);
    let separators = partitions.saturating_sub(1);
    requested.min(span.saturating_sub(partitions).max(0) / separators)
}

#[cfg(test)]
mod tests {
    use super::{LayoutGaps, LayoutRect, MasterRatio, master_stack};

    #[test]
    fn new_master_owns_left_half_and_stack_partitions_the_right() {
        let tiles = master_stack(
            LayoutRect::new((10, 20), (801, 601)),
            4,
            MasterRatio::default(),
            LayoutGaps::default(),
        );

        assert_eq!(tiles[0], LayoutRect::new((10, 20), (400, 601)));
        assert_eq!(tiles[1], LayoutRect::new((410, 20), (401, 201)));
        assert_eq!(tiles[2], LayoutRect::new((410, 221), (401, 200)));
        assert_eq!(tiles[3], LayoutRect::new((410, 421), (401, 200)));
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
                    LayoutGaps::new(8, 8, false)
                )
                .is_empty()
            );
            for count in 1..=8 {
                let tiles = master_stack(
                    bounds,
                    count,
                    MasterRatio::default(),
                    LayoutGaps::new(8, 8, false),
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

    #[test]
    fn master_ratio_stays_safe_and_changes_only_the_split_axis() {
        let bounds = LayoutRect::new((10, 20), (1000, 600));
        let mut ratio = MasterRatio::default();
        assert!(ratio.adjust(true));
        let tiles = master_stack(bounds, 3, ratio, LayoutGaps::default());
        assert_eq!(tiles[0], LayoutRect::new((10, 20), (550, 600)));
        assert_eq!(tiles[1], LayoutRect::new((560, 20), (450, 300)));
        assert_eq!(tiles[2], LayoutRect::new((560, 320), (450, 300)));

        while ratio.adjust(true) {}
        assert!(!ratio.adjust(true));
        assert_eq!(
            master_stack(bounds, 2, ratio, LayoutGaps::default())[0],
            LayoutRect::new((10, 20), (900, 600))
        );

        while ratio.adjust(false) {}
        assert!(!ratio.adjust(false));
        assert_eq!(
            master_stack(bounds, 2, ratio, LayoutGaps::default())[0],
            LayoutRect::new((10, 20), (100, 600))
        );
    }

    #[test]
    fn gaps_inset_partition_and_distribute_remainders_exactly() {
        let bounds = LayoutRect::new((10, 20), (801, 601));
        let gaps = LayoutGaps::new(8, 8, false);
        let tiles = master_stack(bounds, 4, MasterRatio::default(), gaps);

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
                LayoutGaps::new(8, 8, true)
            ),
            vec![bounds]
        );
        assert_eq!(
            master_stack(bounds, 1, MasterRatio::default(), gaps),
            vec![LayoutRect::new((18, 28), (785, 585))]
        );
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
