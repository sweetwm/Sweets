#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LayoutRect {
    pub(crate) location: (i32, i32),
    pub(crate) size: (i32, i32),
}

impl LayoutRect {
    pub(crate) fn new(location: (i32, i32), size: (i32, i32)) -> Self {
        Self { location, size }
    }
}

pub(crate) fn master_stack(bounds: LayoutRect, view_count: usize) -> Vec<LayoutRect> {
    let width = bounds.size.0.max(0);
    let height = bounds.size.1.max(0);
    if view_count == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    if view_count == 1 {
        return vec![LayoutRect::new(bounds.location, (width, height))];
    }

    let master_width = (width / 2).max(1);
    let stack_width = width - master_width;
    let stack_count = view_count - 1;
    let stack_count_i64 = i64::try_from(stack_count).unwrap_or(i64::MAX);
    let height_i64 = i64::from(height);
    let base_height = height_i64 / stack_count_i64;
    let extra_height = height_i64 % stack_count_i64;
    let stack_x = bounds.location.0.saturating_add(master_width);
    let mut stack_y = bounds.location.1;
    let mut tiles = Vec::with_capacity(view_count);

    tiles.push(LayoutRect::new(bounds.location, (master_width, height)));
    for index in 0..stack_count {
        let index_i64 = i64::try_from(index).unwrap_or(i64::MAX);
        let tile_height_i64 = base_height + i64::from(index_i64 < extra_height);
        let tile_height = i32::try_from(tile_height_i64).unwrap_or(i32::MAX);
        tiles.push(LayoutRect::new(
            (stack_x, stack_y),
            (stack_width, tile_height),
        ));
        stack_y = stack_y.saturating_add(tile_height);
    }

    tiles
}

#[cfg(test)]
mod tests {
    use super::{LayoutRect, master_stack};

    #[test]
    fn new_master_owns_left_half_and_stack_partitions_the_right() {
        let tiles = master_stack(LayoutRect::new((10, 20), (801, 601)), 4);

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
            assert!(master_stack(bounds, 0).is_empty());
            for count in 1..=8 {
                let tiles = master_stack(bounds, count);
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
