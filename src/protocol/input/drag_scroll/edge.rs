use crate::layout::{LayoutRect, StripAxes};

pub(super) fn depth(
    bounds: LayoutRect,
    axes: StripAxes,
    point: (f64, f64),
    neighbours: impl Iterator<Item = LayoutRect>,
) -> Option<f64> {
    let (along, across) = axes.point(point);
    let (low, high) = axes.along_span(bounds);
    let (cross_low, cross_high) = axes.across_screen_span(bounds);
    if across < f64::from(cross_low)
        || across >= f64::from(cross_high)
        || along < f64::from(low)
        || along > f64::from(high)
    {
        return None;
    }
    let band = 48.0_f64.min(f64::from(high - low) / 2.0);
    if band <= 0.0 {
        return None;
    }
    let (depth, outside) = if along < f64::from(low) + band {
        ((along - f64::from(low) - band) / band, f64::from(low) - 0.5)
    } else if along > f64::from(high) - band {
        (
            (along - f64::from(high) + band) / band,
            f64::from(high) + 0.5,
        )
    } else {
        return None;
    };
    if neighbours.into_iter().any(|bounds| {
        let (low, high) = axes.along_span(bounds);
        let (cross_low, cross_high) = axes.across_screen_span(bounds);
        outside >= f64::from(low)
            && outside < f64::from(high)
            && across >= f64::from(cross_low)
            && across < f64::from(cross_high)
    }) {
        return None;
    }
    Some(depth.clamp(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sweets_config::StripDirection;

    #[test]
    fn only_exterior_edges_pan_in_each_orientation() {
        let bounds = LayoutRect::new((200, 100), (600, 400));
        let right = LayoutRect::new((800, 100), (400, 400));
        for (direction, point, sign) in [
            (StripDirection::Right, (799.0, 300.0), 1.0),
            (StripDirection::Left, (799.0, 300.0), -1.0),
            (StripDirection::Down, (500.0, 499.0), 1.0),
            (StripDirection::Up, (500.0, 499.0), -1.0),
        ] {
            let axes = StripAxes::new(direction);
            assert_eq!(
                depth(bounds, axes, point, [].into_iter())
                    .expect("outer edge has a depth")
                    .signum(),
                sign
            );
            assert!(depth(bounds, axes, (500.0, 300.0), [].into_iter()).is_none());
            if axes.horizontal() {
                assert!(depth(bounds, axes, point, [right].into_iter()).is_none());
                let above = LayoutRect::new((800, -400), (400, 400));
                assert!(depth(bounds, axes, point, [above].into_iter()).is_some());
            }
        }
    }
}
