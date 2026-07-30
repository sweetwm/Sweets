use smithay::utils::{Logical, Physical, Point, Rectangle};

pub(super) fn physical_rect_from_rounded_edges(
    geometry: Rectangle<i32, Logical>,
    output_geometry: Rectangle<i32, Logical>,
    scale: f64,
) -> Rectangle<i32, Physical> {
    let start = geometry.loc - output_geometry.loc;
    let end: Point<i32, Logical> = (
        start.x.saturating_add(geometry.size.w),
        start.y.saturating_add(geometry.size.h),
    )
        .into();
    let start: Point<i32, Physical> = start.to_physical_precise_round(scale);
    let end: Point<i32, Physical> = end.to_physical_precise_round(scale);
    Rectangle::new(
        start,
        (
            end.x.saturating_sub(start.x).max(0),
            end.y.saturating_sub(start.y).max(0),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Rectangle};

    use super::physical_rect_from_rounded_edges;

    #[test]
    fn shared_fractional_scale_edges_and_clips_stay_aligned() {
        let output = Rectangle::<i32, Logical>::new((0, 0).into(), (2560, 1440).into());
        let top = Rectangle::new((631, 8).into(), (1929, 4).into());
        let right = Rectangle::new((2556, 12).into(), (4, 1420).into());
        let content = Rectangle::new((1001, 12).into(), (1547, 1420).into());

        let top = physical_rect_from_rounded_edges(top, output, 1.5);
        let right = physical_rect_from_rounded_edges(right, output, 1.5);
        let content = physical_rect_from_rounded_edges(content, output, 1.5);

        assert_eq!(top.loc.x.saturating_add(top.size.w), 3840);
        assert_eq!(right.loc.x.saturating_add(right.size.w), 3840);
        assert_eq!(top.loc.y.saturating_add(top.size.h), right.loc.y);
        assert_eq!(content.loc.x.saturating_add(content.size.w), 3822);
    }
}
