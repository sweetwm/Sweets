mod capture;
mod element;
mod geometry;
mod parameters;
mod resources;
mod shaders;

pub(crate) use element::SceneBlurRenderElement;

use smithay::utils::{Logical, Rectangle};

use crate::shell::SceneBlur;

pub(super) fn render_element(
    renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
    blur: &SceneBlur,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
) -> Option<SceneBlurRenderElement> {
    let parameters = parameters::BlurParameters::for_strength(blur.strength);
    let geometry = geometry::BlurGeometry::for_output(
        blur.geometry,
        output_geometry,
        output_scale,
        parameters.expanded_radius,
        blur.radius,
    )?;
    let shaders = shaders::get(renderer)?;
    Some(SceneBlurRenderElement::new(
        blur, geometry, parameters, shaders,
    ))
}
