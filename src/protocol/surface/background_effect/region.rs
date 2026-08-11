use std::sync::Arc;

use smithay::{
    utils::{Logical, Rectangle},
    wayland::compositor::{RectangleKind, RegionAttributes},
};

pub(super) const MAX_REGION_OPERATIONS: usize = 256;
pub(super) const MAX_REGION_RECTANGLES: usize = 256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ProcessedRegion {
    Unset,
    Ready(Arc<Vec<Rectangle<i32, Logical>>>),
    TooComplex,
}

pub(super) fn process(region: Option<&RegionAttributes>) -> ProcessedRegion {
    let Some(region) = region else {
        return ProcessedRegion::Unset;
    };
    if region.rects.len() > MAX_REGION_OPERATIONS {
        return ProcessedRegion::TooComplex;
    }

    let mut result = Vec::new();
    for (kind, rect) in &region.rects {
        let Some(rect) = normalized(*rect) else {
            continue;
        };
        match kind {
            RectangleKind::Add => {
                let additions = rect.subtract_rects(result.iter().copied());
                if result.len().saturating_add(additions.len()) > MAX_REGION_RECTANGLES {
                    return ProcessedRegion::TooComplex;
                }
                result.extend(additions);
            }
            RectangleKind::Subtract => {
                result = Rectangle::subtract_rects_many_in_place(result, [rect]);
                if result.len() > MAX_REGION_RECTANGLES {
                    return ProcessedRegion::TooComplex;
                }
            }
        }
    }
    ProcessedRegion::Ready(Arc::new(result))
}

fn normalized(rect: Rectangle<i32, Logical>) -> Option<Rectangle<i32, Logical>> {
    if rect.size.w <= 0 || rect.size.h <= 0 {
        return None;
    }
    let right = rect.loc.x.saturating_add(rect.size.w);
    let bottom = rect.loc.y.saturating_add(rect.size.h);
    let width = right.saturating_sub(rect.loc.x);
    let height = bottom.saturating_sub(rect.loc.y);
    (width > 0 && height > 0).then(|| Rectangle::new(rect.loc, (width, height).into()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use smithay::{
        utils::Rectangle,
        wayland::compositor::{RectangleKind, RegionAttributes},
    };

    use super::{MAX_REGION_OPERATIONS, ProcessedRegion, process};

    #[test]
    fn ordered_add_and_subtract_produce_bounded_non_overlapping_rectangles() {
        let region = RegionAttributes {
            rects: vec![
                (
                    RectangleKind::Add,
                    Rectangle::new((0, 0).into(), (100, 100).into()),
                ),
                (
                    RectangleKind::Subtract,
                    Rectangle::new((25, 25).into(), (50, 50).into()),
                ),
                (
                    RectangleKind::Add,
                    Rectangle::new((40, 40).into(), (20, 20).into()),
                ),
            ],
        };
        let ProcessedRegion::Ready(rects) = process(Some(&region)) else {
            panic!("the bounded region should be accepted");
        };
        assert!(rects.iter().all(|rect| !rect.is_empty()));
        for (index, rect) in rects.iter().enumerate() {
            assert!(
                rects[index + 1..]
                    .iter()
                    .all(|other| !rect.overlaps(*other))
            );
        }
        assert!(rects.iter().any(|rect| rect.contains((50, 50))));
        assert!(!rects.iter().any(|rect| rect.contains((30, 30))));
        assert_eq!(
            rects
                .iter()
                .map(|rect| i64::from(rect.size.w) * i64::from(rect.size.h))
                .sum::<i64>(),
            7_900
        );
    }

    #[test]
    fn unset_empty_and_over_complex_regions_remain_distinct() {
        assert_eq!(process(None), ProcessedRegion::Unset);
        assert_eq!(
            process(Some(&RegionAttributes::default())),
            ProcessedRegion::Ready(Arc::new(Vec::new()))
        );
        let region = RegionAttributes {
            rects: (0..=MAX_REGION_OPERATIONS)
                .map(|x| {
                    (
                        RectangleKind::Add,
                        Rectangle::new((x as i32, 0).into(), (1, 1).into()),
                    )
                })
                .collect(),
        };
        assert_eq!(process(Some(&region)), ProcessedRegion::TooComplex);
    }
}
