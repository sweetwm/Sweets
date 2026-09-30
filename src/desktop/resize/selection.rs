use sweets_config::{ResizeCorner, ResizeMode};

use crate::{desktop::ResizeEdge, layout::LayoutRect};

impl ResizeEdge {
    pub(crate) fn for_binding(
        geometry: LayoutRect,
        pointer: (f64, f64),
        floating: bool,
        mode: ResizeMode,
    ) -> Self {
        let quadrant = Self::from_quadrant(geometry, pointer);
        if !floating {
            return quadrant;
        }
        match mode {
            ResizeMode::Corner(corner) => match corner {
                ResizeCorner::Automatic => quadrant,
                ResizeCorner::TopLeft => Self::new(true, false, true, false),
                ResizeCorner::TopRight => Self::new(false, true, true, false),
                ResizeCorner::BottomLeft => Self::new(true, false, false, true),
                ResizeCorner::BottomRight => Self::new(false, true, false, true),
            },
            ResizeMode::Horizontal => Self::new(quadrant.left, quadrant.right, false, false),
            ResizeMode::Vertical => Self::new(false, false, quadrant.top, quadrant.bottom),
            ResizeMode::Directional => {
                let x = pointer.0 - f64::from(geometry.location.0);
                let y = pointer.1 - f64::from(geometry.location.1);
                let third_w = f64::from(geometry.size.0) / 3.0;
                let third_h = f64::from(geometry.size.1) / 3.0;
                let edge = Self::new(
                    x < third_w,
                    x >= third_w * 2.0,
                    y < third_h,
                    y >= third_h * 2.0,
                );
                if edge.is_valid() { edge } else { quadrant }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{desktop::ResizeEdge, layout::LayoutRect};
    use sweets_config::{ResizeCorner, ResizeMode};

    #[test]
    fn directional_regions_select_sides_corners_and_center_quadrants() {
        for geometry in [
            LayoutRect::new((-150, 230), (300, 90)),
            LayoutRect::new((700, -900), (90, 300)),
        ] {
            for (x, y, expected) in [
                (0.1, 0.1, ResizeEdge::new(true, false, true, false)),
                (0.5, 0.1, ResizeEdge::new(false, false, true, false)),
                (0.9, 0.1, ResizeEdge::new(false, true, true, false)),
                (0.1, 0.5, ResizeEdge::new(true, false, false, false)),
                (0.9, 0.5, ResizeEdge::new(false, true, false, false)),
                (0.1, 0.9, ResizeEdge::new(true, false, false, true)),
                (0.5, 0.9, ResizeEdge::new(false, false, false, true)),
                (0.9, 0.9, ResizeEdge::new(false, true, false, true)),
                (0.4, 0.4, ResizeEdge::new(true, false, true, false)),
                (0.6, 0.4, ResizeEdge::new(false, true, true, false)),
                (0.4, 0.6, ResizeEdge::new(true, false, false, true)),
                (0.6, 0.6, ResizeEdge::new(false, true, false, true)),
                (1.0 / 3.0, 0.1, ResizeEdge::new(false, false, true, false)),
                (2.0 / 3.0, 0.5, ResizeEdge::new(false, true, false, false)),
                (0.5, 1.0 / 3.0, ResizeEdge::new(false, true, true, false)),
                (0.5, 2.0 / 3.0, ResizeEdge::new(false, false, false, true)),
            ] {
                let pointer = (
                    f64::from(geometry.location.0) + f64::from(geometry.size.0) * x,
                    f64::from(geometry.location.1) + f64::from(geometry.size.1) * y,
                );
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, true, ResizeMode::Directional),
                    expected
                );
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, false, ResizeMode::Directional),
                    ResizeEdge::from_quadrant(geometry, pointer)
                );
            }
        }
    }

    #[test]
    fn axis_modes_select_only_the_pressed_half_and_leave_tiled_selection_alone() {
        let geometry = LayoutRect::new((-300, 100), (300, 90));
        for pointer in [
            (-280.0, 110.0),
            (-20.0, 110.0),
            (-280.0, 180.0),
            (-20.0, 180.0),
            (-150.0, 145.0),
        ] {
            let quadrant = ResizeEdge::from_quadrant(geometry, pointer);
            for (mode, expected) in [
                (
                    ResizeMode::Horizontal,
                    ResizeEdge::new(quadrant.left, quadrant.right, false, false),
                ),
                (
                    ResizeMode::Vertical,
                    ResizeEdge::new(false, false, quadrant.top, quadrant.bottom),
                ),
            ] {
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, true, mode),
                    expected
                );
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, false, mode),
                    quadrant
                );
            }
        }
    }

    #[test]
    fn fixed_corner_overrides_pointer_quadrant_only_for_floating_grabs() {
        let geometry = LayoutRect::new((100, 200), (200, 100));
        let corners = [
            (
                ResizeCorner::TopLeft,
                ResizeEdge::new(true, false, true, false),
            ),
            (
                ResizeCorner::TopRight,
                ResizeEdge::new(false, true, true, false),
            ),
            (
                ResizeCorner::BottomLeft,
                ResizeEdge::new(true, false, false, true),
            ),
            (
                ResizeCorner::BottomRight,
                ResizeEdge::new(false, true, false, true),
            ),
        ];
        for (corner, expected) in corners {
            for pointer in [
                (125.0, 225.0),
                (275.0, 225.0),
                (125.0, 275.0),
                (275.0, 275.0),
            ] {
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, true, ResizeMode::Corner(corner)),
                    expected
                );
                assert_eq!(
                    ResizeEdge::for_binding(geometry, pointer, false, ResizeMode::Corner(corner)),
                    ResizeEdge::from_quadrant(geometry, pointer)
                );
            }
        }
        assert_eq!(
            ResizeEdge::for_binding(geometry, (125.0, 225.0), true, ResizeMode::default()),
            ResizeEdge::new(true, false, true, false)
        );
    }
}
