const MAX_WIDTH_SHARE: f64 = 0.6;
const MAX_HEIGHT_SHARE: f64 = 0.8;
const PREFERRED_WIDTH: i32 = 560;

/// the contiguous run the panel shows, always containing the selection
pub(super) fn visible_entries(
    rows: usize,
    selected: usize,
    row_pitch: i32,
    available: i32,
) -> std::ops::Range<usize> {
    let capacity = if row_pitch <= 0 {
        rows
    } else {
        (available / row_pitch).max(1) as usize
    }
    .min(rows)
    .max(1);
    let start = selected
        .saturating_sub(capacity / 2)
        .min(rows.saturating_sub(capacity));
    start..start + capacity
}

pub(super) fn panel_width(output_width: i32, scale: i32) -> i32 {
    let maximum = ((f64::from(output_width) * MAX_WIDTH_SHARE) as i32).max(1);
    PREFERRED_WIDTH.min(maximum).max(1).saturating_mul(scale)
}

pub(super) fn maximum_panel_height(output_height: i32, scale: i32) -> i32 {
    ((f64::from(output_height) * MAX_HEIGHT_SHARE) as i32)
        .max(1)
        .saturating_mul(scale)
}

#[cfg(test)]
mod tests {
    use super::visible_entries;

    #[test]
    fn the_visible_run_always_contains_the_selection() {
        // four rows fit, so a selection past them scrolls the run
        assert_eq!(visible_entries(10, 0, 10, 40), 0..4);
        assert_eq!(visible_entries(10, 5, 10, 40), 3..7);
        assert_eq!(visible_entries(10, 9, 10, 40), 6..10);
        // a panel with room for less than one row still draws the selection
        assert_eq!(visible_entries(10, 7, 10, 0), 7..8);
        assert_eq!(visible_entries(3, 2, 10, 400), 0..3);
    }
}
