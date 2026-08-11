use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

use super::super::{geometry::physical_rect_from_rounded_edges, rounding::fitted_radius};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct BlurGeometry {
    pub(super) capture: Rectangle<i32, Physical>,
    pub(super) mask: Rectangle<i32, Physical>,
    pub(super) radius: [i32; 4],
}

impl BlurGeometry {
    pub(super) fn for_output(
        effect: Rectangle<i32, Logical>,
        output: Rectangle<i32, Logical>,
        scale: f64,
        expansion: i32,
        radius: sweets_config::CornerRadius,
    ) -> Option<Self> {
        let mask = physical_rect_from_rounded_edges(effect, output, scale).intersection(
            Rectangle::from_size(output.size.to_physical_precise_round(scale)),
        )?;
        if mask.is_empty() {
            return None;
        }
        let output_bounds = Rectangle::from_size(output.size.to_physical_precise_round(scale));
        let capture = expanded_clamped(mask, expansion, output_bounds)?;
        let mut local_mask = mask;
        local_mask.loc -= capture.loc;
        let logical_radius = fitted_radius(radius, effect.size.to_f64());
        let physical_radius = logical_radius.map(|value| (value * scale as f32).round() as i32);
        Some(Self {
            capture,
            mask: local_mask,
            radius: physical_radius,
        })
    }
}

fn expanded_clamped(
    rect: Rectangle<i32, Physical>,
    expansion: i32,
    bounds: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let expansion = expansion.max(0);
    let location = Point::from((
        rect.loc.x.saturating_sub(expansion),
        rect.loc.y.saturating_sub(expansion),
    ));
    let size = Size::from((
        rect.size.w.saturating_add(expansion.saturating_mul(2)),
        rect.size.h.saturating_add(expansion.saturating_mul(2)),
    ));
    Rectangle::new(location, size).intersection(bounds)
}

#[cfg(test)]
mod tests {
    use smithay::utils::Rectangle;

    use super::BlurGeometry;

    #[test]
    fn capture_expansion_is_clipped_to_the_output_and_mask_stays_local() {
        let geometry = BlurGeometry::for_output(
            Rectangle::new((90, 40).into(), (30, 30).into()),
            Rectangle::new((0, 0).into(), (100, 80).into()),
            1.0,
            20,
            sweets_config::CornerRadius::uniform(12),
        )
        .expect("the effect intersects the output");
        assert_eq!(
            geometry.capture,
            Rectangle::new((70, 20).into(), (30, 60).into())
        );
        assert_eq!(
            geometry.mask,
            Rectangle::new((20, 20).into(), (10, 30).into())
        );
        assert_eq!(geometry.radius, [12; 4]);
    }

    #[test]
    fn off_output_effect_has_no_resource_geometry() {
        assert!(
            BlurGeometry::for_output(
                Rectangle::new((120, 10).into(), (20, 20).into()),
                Rectangle::new((0, 0).into(), (100, 80).into()),
                1.0,
                20,
                sweets_config::CornerRadius::default(),
            )
            .is_none()
        );
    }
}
