use smithay::backend::renderer::gles::GlesRenderer;

use crate::shell::SceneElement;

use super::{CursorRenderer, SceneOutput, blur::PreparedOptimizedBlur, surface_tree};

impl CursorRenderer {
    pub(super) fn prepare_optimized_blur(
        &self,
        renderer: &mut GlesRenderer,
        scene: &[SceneElement],
        output: SceneOutput<'_>,
    ) -> Option<PreparedOptimizedBlur> {
        if !has_demand(scene, output) {
            self.optimized_blur.borrow_mut().release();
            return None;
        }
        let sources = scene
            .iter()
            .filter_map(|element| match element {
                SceneElement::Surface(surface)
                    if surface.optimized_blur_source
                        && surface.visible_on_output(output.name, output.geometry) =>
                {
                    Some(surface)
                }
                _ => None,
            })
            .flat_map(|surface| {
                surface_tree::render(renderer, surface, output.geometry, output.scale, None)
                    .into_iter()
                    .map(|node| node.surface)
            })
            .collect::<Vec<_>>();
        let size = output
            .geometry
            .size
            .to_f64()
            .to_physical(output.scale)
            .to_i32_round();
        self.optimized_blur.borrow_mut().prepare(
            renderer,
            output.name,
            size,
            output.scale,
            output.transform,
            output.clear_color,
            optimized_strength(scene, output)?,
            &sources,
        )
    }
}

fn has_demand(scene: &[SceneElement], output: SceneOutput<'_>) -> bool {
    scene.iter().any(|element| {
        element.visible_on_output(output.name, output.geometry)
            && match element {
                SceneElement::Blur(effect) => effect.mode == sweets_config::BlurMode::Optimized,
                SceneElement::Surface(surface) => {
                    surface
                        .protocol_blur
                        .is_some_and(|blur| blur.mode == sweets_config::BlurMode::Optimized)
                        && surface.has_protocol_blur()
                }
                _ => false,
            }
    })
}

fn optimized_strength(
    scene: &[SceneElement],
    output: SceneOutput<'_>,
) -> Option<sweets_config::BlurStrength> {
    scene.iter().find_map(|element| {
        if !element.visible_on_output(output.name, output.geometry) {
            return None;
        }
        match element {
            SceneElement::Blur(effect) if effect.mode == sweets_config::BlurMode::Optimized => {
                Some(effect.strength)
            }
            SceneElement::Surface(surface) => surface.protocol_blur.and_then(|blur| {
                (blur.mode == sweets_config::BlurMode::Optimized).then_some(blur.strength)
            }),
            _ => None,
        }
    })
}
