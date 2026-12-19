mod alpha_mask;
mod capture;
mod element;
mod failure;
mod finish;
mod geometry;
mod optimized;
mod parameters;
mod resources;
mod shaders;

use smithay::backend::renderer::{element::render_elements, gles::GlesRenderer};

pub(crate) use alpha_mask::AlphaMaskCache;
pub(super) use alpha_mask::RetainedAlphaMask;
pub(crate) use failure::{BlurPass, render_with_blur_fallback};
pub(crate) use optimized::{
    OptimizedBlurCache, OptimizedBlurStats, PreparedBackdrop, PreparedOptimizedBlur,
};
pub(crate) use parameters::MAX_EXPANDED_RADIUS;

render_elements! {
    pub(crate) BlurRenderElement<=GlesRenderer>;
    Scene=element::SceneBlurRenderElement,
    Optimized=optimized::OptimizedBlurRenderElement,
}

use smithay::utils::{Logical, Rectangle};

use crate::shell::{SceneBlur, SceneBlurAlphaSource};

impl BlurRenderElement {
    pub(super) fn behind_border(mut self, alpha: f32) -> Self {
        let geometry = match &mut self {
            Self::Scene(element) => &mut element.geometry,
            Self::Optimized(element) => &mut element.geometry,
            _ => return self,
        };
        geometry.foreground_border_alpha = alpha;
        self
    }
}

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
    alpha_masks: Option<&mut AlphaMaskCache>,
    retained: Option<&RetainedAlphaMask>,
) -> Option<BlurRenderElement> {
    let parameters = parameters::BlurParameters::for_strength(blur.strength);
    let geometry = geometry::BlurGeometry::for_render(
        blur,
        output_geometry,
        output_scale,
        parameters.expanded_radius,
    )?;
    let shaders = shaders::get(renderer)?;
    let alpha_mask = match blur.alpha_mask.as_ref() {
        Some(mask) if matches!(mask.source, SceneBlurAlphaSource::Close { .. }) => retained
            .and_then(|retained| {
                retained.for_close(renderer, mask, &geometry, output_geometry, output_scale)
            }),
        Some(_) => {
            match alpha_masks?.prepare(renderer, blur, &geometry, output_geometry, output_scale) {
                alpha_mask::AlphaMaskOutcome::Masked(mask) => Some(mask),
                // a mask with no content must not erase the effect it qualifies.
                alpha_mask::AlphaMaskOutcome::Unmasked => None,
                alpha_mask::AlphaMaskOutcome::Failed => return None,
            }
        }
        None => None,
    };
    Some(match blur.mode {
        sweets_config::BlurMode::Scene => {
            element::SceneBlurRenderElement::new(blur, geometry, parameters, shaders, alpha_mask)
                .into()
        }
        sweets_config::BlurMode::Optimized => optimized::OptimizedBlurRenderElement::new(
            blur, geometry, shaders, optimized?, alpha_mask,
        )
        .into(),
    })
}
