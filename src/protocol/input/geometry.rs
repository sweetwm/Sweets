use smithay::utils::{Logical, Point, Rectangle};

pub(in crate::protocol) fn bounding_geometry(
    mut geometries: impl Iterator<Item = Rectangle<i32, Logical>>,
) -> Option<Rectangle<i32, Logical>> {
    let first = geometries.next()?;
    Some(geometries.fold(first, |bounds, geometry| bounds.merge(geometry)))
}

pub(in crate::protocol) fn clamp_to_outputs(
    point: Point<f64, Logical>,
    geometries: impl Iterator<Item = Rectangle<i32, Logical>>,
) -> Option<Point<f64, Logical>> {
    let geometries = geometries.collect::<Vec<_>>();
    if geometries
        .iter()
        .any(|geometry| geometry.to_f64().contains(point))
    {
        return Some(point);
    }

    geometries
        .into_iter()
        .map(|geometry| {
            let minimum = geometry.loc.to_f64();
            let maximum = Point::<f64, Logical>::from((
                f64::from(geometry.loc.x + geometry.size.w - 1),
                f64::from(geometry.loc.y + geometry.size.h - 1),
            ));
            let clamped = Point::from((
                point.x.clamp(minimum.x, maximum.x),
                point.y.clamp(minimum.y, maximum.y),
            ));
            let delta = clamped - point;
            (delta.x * delta.x + delta.y * delta.y, clamped)
        })
        .min_by(|(first, _), (second, _)| first.total_cmp(second))
        .map(|(_, point)| point)
}

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Point, Rectangle};

    use super::clamp_to_outputs;

    #[test]
    fn pointer_clamps_to_the_nearest_active_output() {
        let outputs = [
            Rectangle::<i32, Logical>::new((0, 0).into(), (100, 100).into()),
            Rectangle::new((200, 0).into(), (100, 100).into()),
        ];

        assert_eq!(
            clamp_to_outputs(Point::from((140.0, 20.0)), outputs.into_iter()),
            Some((99.0, 20.0).into())
        );
        assert_eq!(
            clamp_to_outputs(Point::from((290.0, 50.0)), outputs.into_iter()),
            Some((290.0, 50.0).into())
        );
    }
}
