use std::ops::Range;

pub(super) struct Geometry {
    pub(super) width: i32,
    pub(super) padding: i32,
    pub(super) gap: i32,
    pub(super) gutter: i32,
    pub(super) tile_width: i32,
    pub(super) start_x: i32,
    pub(super) visible: Range<usize>,
}

impl Geometry {
    pub(super) fn new(
        count: usize,
        selected: usize,
        available: i32,
        wanted_tile: i32,
        minimum_width: i32,
    ) -> Self {
        let count_i32 = i32::try_from(count).unwrap_or(i32::MAX);
        let wanted = wanted_tile
            .saturating_add(12)
            .saturating_mul(count_i32)
            .saturating_add(12);
        let width = wanted.max(minimum_width).min(available.max(1));
        let padding = 12.min((width - 1) / 2);
        let inner = width - padding * 2;
        let gap = 12.min(inner / 4);
        let gutter = if wanted > width {
            16.min((inner - 1) / 4)
        } else {
            0
        };
        let room = inner - gutter * 2;
        let tile_width = wanted_tile.min(room).max(1);
        let capacity = ((room + gap) / (tile_width + gap)).max(1);
        let visible = super::super::layout::visible_entries(count, selected, 1, capacity);
        let used = (tile_width + gap) * visible.len() as i32 - gap;
        Self {
            width,
            padding,
            gap,
            gutter,
            tile_width,
            start_x: (width - used) / 2,
            visible,
        }
    }

    pub(super) fn tile_x(&self, index: usize) -> i32 {
        self.start_x + (index - self.visible.start) as i32 * (self.tile_width + self.gap)
    }
}

#[cfg(test)]
mod tests {
    use super::Geometry;

    #[test]
    fn the_selected_tile_and_edge_indicators_fit_without_changing_panel_width() {
        for width in [1, 24, 80, 240, 480, 1280] {
            for count in 1..=64 {
                let mut previous_width = None;
                for selected in 0..count {
                    let strip = Geometry::new(count, selected, width, 84, 0);
                    assert!(strip.visible.contains(&selected));
                    assert!(strip.width <= width);
                    assert!(strip.tile_width > 0);
                    for index in strip.visible.clone() {
                        let x = strip.tile_x(index);
                        assert!(x >= strip.padding + strip.gutter);
                        assert!(x + strip.tile_width <= strip.width - strip.padding - strip.gutter);
                    }
                    if let Some(previous) = previous_width {
                        assert_eq!(strip.width, previous);
                    }
                    previous_width = Some(strip.width);
                }
            }
        }
    }
}
