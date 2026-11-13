use smithay::backend::renderer::{
    Color32F,
    element::{Id, Kind, solid::SolidColorRenderElement},
};

use super::*;

#[test]
fn opaque_output_coverage_respects_physical_origin_and_partial_alpha() {
    let bounds = Rectangle::new((0, 0).into(), (1500, 1200).into());
    let scale = Scale::from(1.5);
    let element = |geometry, alpha| {
        SolidColorRenderElement::new(
            Id::new(),
            geometry,
            0,
            Color32F::new(0.0, 0.0, 0.0, alpha),
            Kind::Unspecified,
        )
    };
    // a scene root's cropped physical geometry can have a negative origin
    assert!(covers_output(
        &element(Rectangle::new((-2, -3).into(), (1502, 1203).into()), 1.0),
        scale,
        bounds
    ));
    assert!(!covers_output(
        &element(Rectangle::new((1, 0).into(), bounds.size), 1.0),
        scale,
        bounds
    ));
    assert!(!covers_output(&element(bounds, 0.99), scale, bounds));
    assert!(!covers_output(
        &element(Rectangle::new((0, 0).into(), (1499, 1200).into()), 1.0),
        scale,
        bounds
    ));
}
