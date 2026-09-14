use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};

/// whether an output draws the cursor at `location`
pub(super) fn output_holds_cursor(
    output_geometry: Rectangle<i32, Logical>,
    location: Point<f64, Logical>,
) -> bool {
    output_geometry.to_f64().contains(location)
}

pub(super) fn physical_rect_from_rounded_edges(
    geometry: Rectangle<i32, Logical>,
    output_geometry: Rectangle<i32, Logical>,
    scale: f64,
) -> Rectangle<i32, Physical> {
    physical_rect_from_precise_rounded_edges(
        Rectangle::new(
            (geometry.loc - output_geometry.loc).to_f64(),
            geometry.size.to_f64(),
        ),
        scale,
    )
}

/// preserves the logical start phase by rounding both endpoints independently
pub(super) fn physical_rect_from_precise_rounded_edges(
    geometry: Rectangle<f64, Logical>,
    scale: impl Into<Scale<f64>>,
) -> Rectangle<i32, Physical> {
    let scale = scale.into();
    let end: Point<f64, Logical> = (
        geometry.loc.x + geometry.size.w,
        geometry.loc.y + geometry.size.h,
    )
        .into();
    let start: Point<i32, Physical> = geometry.loc.to_physical_precise_round(scale);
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
    use smithay::utils::{Logical, Point, Rectangle};

    use super::{
        output_holds_cursor, physical_rect_from_precise_rounded_edges,
        physical_rect_from_rounded_edges,
    };

    #[test]
    fn the_last_half_logical_pixel_belongs_to_the_output_it_is_on() {
        let left = Rectangle::<i32, Logical>::new((0, 0).into(), (2560, 1440).into());
        let right = Rectangle::<i32, Logical>::new((2560, 0).into(), (2560, 1440).into());

        // rounding to the logical grid first sends this point to 2560, which
        // the left output no longer holds and the right one does
        let edge = Point::<f64, Logical>::from((2559.6, 12.0));
        assert!(output_holds_cursor(left, edge));
        assert!(!output_holds_cursor(right, edge));

        // with no neighbour the same point is drawn nowhere at all
        let bottom = Point::<f64, Logical>::from((12.0, 1439.7));
        assert!(output_holds_cursor(left, bottom));

        assert!(!output_holds_cursor(left, (2560.0, 12.0).into()));
        assert!(output_holds_cursor(right, (2560.0, 12.0).into()));
    }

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

    #[test]
    fn precise_shared_edges_keep_fractional_border_and_content_aligned() {
        let outer = Rectangle::<f64, Logical>::new((997.0, 8.0).into(), (1555.0, 1428.0).into());
        let content =
            Rectangle::<f64, Logical>::new((1001.0, 12.0).into(), (1547.0, 1420.0).into());

        let outer = physical_rect_from_precise_rounded_edges(outer, 1.5);
        let content = physical_rect_from_precise_rounded_edges(content, 1.5);

        assert_eq!(outer.loc.x, 1496);
        assert_eq!(content.loc.x, 1502);
        assert_eq!(content.loc.x.saturating_add(content.size.w), 3822);
        assert_eq!(outer.loc.x.saturating_add(outer.size.w), 3828);
        assert_eq!(content.loc.x - outer.loc.x, 6);
        assert_eq!(
            outer.loc.x.saturating_add(outer.size.w) - content.loc.x.saturating_add(content.size.w),
            6
        );
    }
}
