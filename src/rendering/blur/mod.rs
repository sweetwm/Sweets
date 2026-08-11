mod capture;
mod element;
mod geometry;
mod optimized;
mod parameters;
mod resources;
mod shaders;

use smithay::backend::renderer::{element::render_elements, gles::GlesRenderer};

pub(crate) use optimized::{OptimizedBlurCache, OptimizedBlurStats, PreparedOptimizedBlur};

render_elements! {
    pub(crate) BlurRenderElement<=GlesRenderer>;
    Scene=element::SceneBlurRenderElement,
    Optimized=optimized::OptimizedBlurRenderElement,
}

use smithay::utils::{Logical, Rectangle};

use crate::shell::SceneBlur;

pub(super) fn visible_masks(
    blur: &SceneBlur,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
) -> Option<Vec<smithay::utils::Rectangle<i32, smithay::utils::Physical>>> {
    let geometry = geometry::BlurGeometry::for_output(blur, output_geometry, output_scale, 0)?;
    Some(
        geometry
            .masks
            .into_iter()
            .map(|mut mask| {
                mask.loc += geometry.capture.loc;
                mask
            })
            .collect(),
    )
}

pub(super) fn render_element(
    renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
    blur: &SceneBlur,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    optimized: Option<&PreparedOptimizedBlur>,
) -> Option<BlurRenderElement> {
    let parameters = parameters::BlurParameters::for_strength(blur.strength);
    let geometry = geometry::BlurGeometry::for_output(
        blur,
        output_geometry,
        output_scale,
        parameters.expanded_radius,
    )?;
    let shaders = shaders::get(renderer)?;
    Some(match blur.mode {
        sweets_config::BlurMode::Scene => {
            element::SceneBlurRenderElement::new(blur, geometry, parameters, shaders).into()
        }
        sweets_config::BlurMode::Optimized => {
            optimized::OptimizedBlurRenderElement::new(blur, geometry, shaders, optimized?).into()
        }
    })
}
