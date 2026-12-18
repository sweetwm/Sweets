use std::cell::Cell;

use smithay::{
    backend::renderer::{
        element::{Element, Kind, surface::WaylandSurfaceRenderElement},
        gles::GlesRenderer,
        utils::RendererSurfaceStateUserData,
    },
    utils::{Physical, Rectangle, Scale},
    wayland::compositor::{TraversalAction, with_surface_tree_downward},
};

use crate::shell::{SceneBlur, SceneElement, SceneSurface};

use super::{
    OutputSceneRenderer, RenderTarget, SceneOutput,
    blur::{PreparedBackdrop, visible_masks},
    constant_alpha::surface_constant_alpha_is_opaque,
    geometry::physical_rect_from_rounded_edges,
    surface_tree,
};

const OPAQUE_CULL_RECT_LIMIT: usize = 256;
const OPAQUE_CULL_FRAGMENT_LIMIT: usize = 512;
const OPAQUE_CULL_SUBTRACTION_LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OptimizedDemand {
    None,
    Occluded,
    Visible(sweets_config::BlurStrength),
}

impl OutputSceneRenderer {
    pub(super) fn prepare_optimized_blur(
        &self,
        renderer: &mut GlesRenderer,
        scene: &[SceneElement],
        output: SceneOutput<'_>,
    ) -> Option<PreparedBackdrop> {
        if output.target == RenderTarget::SecureDisplay {
            self.optimized_blur.borrow_mut().release();
            return None;
        }
        let owns_cache = output.target.is_display();
        let wallpaper = scene.iter().any(|element| {
            matches!(element,
            SceneElement::Wallpaper(fill) if fill.output_name == output.name)
        });
        let strength = match optimized_demand(renderer, scene, output) {
            OptimizedDemand::Visible(strength) => Some(strength),
            _ if wallpaper => None,
            OptimizedDemand::None | OptimizedDemand::Occluded if !owns_cache => return None,
            demand => {
                let mut cache = self.optimized_blur.borrow_mut();
                if demand == OptimizedDemand::Occluded {
                    cache.note_occlusion_cull();
                }
                cache.release();
                return None;
            }
        };
        let size = output
            .geometry
            .size
            .to_f64()
            .to_physical(output.scale)
            .to_i32_round();
        if !owns_cache
            && self.optimized_blur.borrow().holds_other_resource(
                renderer,
                output.name,
                size,
                output.scale,
                output.transform,
            )
        {
            return None;
        }
        let mut sources = scene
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
                surface_tree::render(
                    renderer,
                    surface,
                    output.geometry,
                    output.scale,
                    None,
                    crate::color::description::ColorTarget::Sdr,
                )
                .into_iter()
                .map(|node| super::background::BackdropElement::from(node.surface))
            })
            .collect::<Vec<_>>();
        if let Some(artwork) =
            self.background
                .borrow()
                .prepare_artwork(renderer, output.geometry.size, output.scale)
        {
            sources.push(artwork.into());
        }
        if let Some(background) =
            self.background
                .borrow_mut()
                .prepare(renderer, output.geometry.size, output.scale)
        {
            sources.push(background.into());
        }
        if !owns_cache && !self.optimized_blur.borrow().is_empty() {
            return self.optimized_blur.borrow().prepared_for(
                &sources,
                output.scale,
                output.clear_color,
                strength,
            );
        }
        self.optimized_blur.borrow_mut().prepare(
            renderer,
            output.name,
            size,
            output.scale,
            output.transform,
            output.clear_color,
            strength,
            &sources,
        )
    }
}

fn optimized_demand(
    renderer: &mut GlesRenderer,
    scene: &[SceneElement],
    output: SceneOutput<'_>,
) -> OptimizedDemand {
    if !scene.iter().any(|element| match element {
        SceneElement::Surface(surface) => surface
            .protocol_blur
            .is_some_and(|blur| blur.mode == sweets_config::BlurMode::Optimized),
        SceneElement::Blur(blur) => blur.mode == sweets_config::BlurMode::Optimized,
        SceneElement::Resize(_) | SceneElement::OpenFade(_) | SceneElement::CloseFade(_) => true,
        _ => false,
    }) {
        return OptimizedDemand::None;
    }

    // scene and Smithay render elements are front-to-back. Keep this pass
    // conservative: an uncertain cover merely misses an optimization and can
    // never suppress pixels that Smithay would have drawn
    let mut opaque = Vec::new();
    let mut saw_demand = false;
    for element in scene {
        if !element.visible_on_output(output.name, output.geometry) {
            continue;
        }
        match element {
            SceneElement::Surface(surface) => {
                let (surface_demand, strength) =
                    surface_demand(renderer, surface, output, &mut opaque);
                saw_demand |= surface_demand;
                if let Some(strength) = strength {
                    return OptimizedDemand::Visible(strength);
                }
            }
            SceneElement::Blur(effect) if effect.mode == sweets_config::BlurMode::Optimized => {
                saw_demand = true;
                if effect_is_uncovered(effect, output, &opaque) {
                    return OptimizedDemand::Visible(effect.strength);
                }
            }
            SceneElement::Resize(resize) => {
                for effect in resize
                    .protocol_blurs
                    .iter()
                    .chain(resize.blur.iter())
                    .filter(|effect| effect.mode == sweets_config::BlurMode::Optimized)
                {
                    saw_demand = true;
                    if effect_is_uncovered(effect, output, &opaque) {
                        return OptimizedDemand::Visible(effect.strength);
                    }
                }
            }
            SceneElement::OpenFade(open) => {
                for effect in open
                    .protocol_blurs
                    .iter()
                    .chain(open.blur.iter())
                    .filter(|effect| effect.mode == sweets_config::BlurMode::Optimized)
                {
                    saw_demand = true;
                    if effect_is_uncovered(effect, output, &opaque) {
                        return OptimizedDemand::Visible(effect.strength);
                    }
                }
            }
            SceneElement::CloseFade(close) => {
                for effect in close
                    .effects
                    .iter()
                    .filter(|effect| effect.mode == sweets_config::BlurMode::Optimized)
                {
                    saw_demand = true;
                    if effect_is_uncovered(effect, output, &opaque) {
                        return OptimizedDemand::Visible(effect.strength);
                    }
                }
            }
            _ => {}
        }
    }
    if saw_demand {
        OptimizedDemand::Occluded
    } else {
        OptimizedDemand::None
    }
}

fn surface_demand(
    renderer: &mut GlesRenderer,
    scene: &SceneSurface,
    output: SceneOutput<'_>,
    opaque: &mut Vec<Rectangle<i32, Physical>>,
) -> (bool, Option<sweets_config::BlurStrength>) {
    let saw_demand = Cell::new(false);
    let visible = Cell::new(None);
    let scale = Scale::from(output.scale);
    let local_clip = scene
        .clip
        .unwrap_or(output.geometry)
        .intersection(output.geometry);
    let Some(local_clip) = local_clip else {
        return (false, None);
    };
    let local_clip = physical_rect_from_rounded_edges(local_clip, output.geometry, output.scale);
    with_surface_tree_downward(
        &scene.surface,
        surface_tree::TreeLocation::new(scene.location - output.geometry.loc, scale),
        |_, states, location| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return TraversalAction::SkipChildren;
            };
            let guard = data
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(view) = guard.view() else {
                return TraversalAction::SkipChildren;
            };
            TraversalAction::DoChildren(location.offset(view.offset, scale))
        },
        |surface, states, location| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return;
            };
            let guard = data
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(view) = guard.view() else {
                return;
            };
            let location = location.offset(view.offset, scale);
            let remaining = OPAQUE_CULL_RECT_LIMIT - opaque.len();
            let can_cover = scene.opacity >= 1.0
                && scene.rounding.is_none()
                && surface_constant_alpha_is_opaque(states)
                && guard
                    .opaque_regions()
                    .is_some_and(|regions| (1..=remaining).contains(&regions.len()));
            drop(guard);
            if can_cover
                && let Ok(Some(element)) = WaylandSurfaceRenderElement::from_surface(
                    renderer,
                    surface,
                    states,
                    location.physical,
                    scene.opacity,
                    Kind::Unspecified,
                )
            {
                let geometry = element.geometry(scale);
                if let Some(clip) = geometry.intersection(local_clip) {
                    opaque.extend(element.opaque_regions(scale).into_iter().filter_map(
                        |mut region| {
                            region.loc += geometry.loc;
                            region.intersection(clip).filter(|part| !part.is_empty())
                        },
                    ));
                }
            }
            let Some(config) = scene.protocol_blur else {
                return;
            };
            if config.mode != sweets_config::BlurMode::Optimized {
                return;
            }
            let Some(effect) =
                scene.protocol_blur_at(states, location.logical + output.geometry.loc, view.dst)
            else {
                return;
            };
            saw_demand.set(true);
            if effect_is_uncovered(&effect, output, opaque) {
                visible.set(Some(config.strength));
            }
        },
        |_, _, _| visible.get().is_none(),
    );
    (saw_demand.get(), visible.get())
}

fn effect_is_uncovered(
    effect: &SceneBlur,
    output: SceneOutput<'_>,
    opaque: &[Rectangle<i32, Physical>],
) -> bool {
    let Some(masks) = visible_masks(effect, output.geometry, output.scale) else {
        return false;
    };
    let mut remaining_subtractions = OPAQUE_CULL_SUBTRACTION_LIMIT;
    masks
        .into_iter()
        .any(|mask| mask_is_uncovered(mask, opaque, &mut remaining_subtractions))
}

fn mask_is_uncovered(
    mask: Rectangle<i32, Physical>,
    opaque: &[Rectangle<i32, Physical>],
    remaining_subtractions: &mut usize,
) -> bool {
    let mut uncovered = vec![mask];
    for cover in opaque {
        if uncovered.len() > *remaining_subtractions {
            return true;
        }
        *remaining_subtractions -= uncovered.len();
        uncovered = Rectangle::subtract_rects_many_in_place(uncovered, [*cover]);
        if uncovered.is_empty() {
            return false;
        }
        if uncovered.len() > OPAQUE_CULL_FRAGMENT_LIMIT {
            return true;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use smithay::{
        backend::renderer::element::Id,
        utils::{Rectangle, Transform},
    };

    use crate::shell::SceneBlur;

    use super::{SceneOutput, effect_is_uncovered};

    fn output<'a>(name: &'a str, scale: f64) -> SceneOutput<'a> {
        SceneOutput {
            geometry: Rectangle::new((100, 50).into(), (100, 80).into()),
            name,
            scale,
            transform: Transform::Normal,
            clear_color: [0.0; 4],
            target: super::super::RenderTarget::Display,
            color: crate::color::description::ColorTarget::Sdr,
        }
    }

    fn effect(regions: Option<Vec<Rectangle<i32, smithay::utils::Logical>>>) -> SceneBlur {
        SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry: Rectangle::new((110, 60).into(), (40, 30).into()),
            radius: sweets_config::CornerRadius::default(),
            regions: regions.map(Arc::new),
            clip: None,
            mode: sweets_config::BlurMode::Optimized,
            strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 1.0,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        }
    }

    #[test]
    fn exact_fractional_physical_coverage_culls_the_effect() {
        let output = output("test", 1.5);
        let effect = effect(None);
        let exact_cover = Rectangle::new((15, 15).into(), (60, 45).into());
        assert!(!effect_is_uncovered(&effect, output, &[exact_cover]));
    }

    #[test]
    fn a_single_physical_pixel_gap_keeps_the_effect_visible() {
        let output = output("test", 1.5);
        let effect = effect(None);
        let incomplete_cover = Rectangle::new((15, 15).into(), (59, 45).into());
        assert!(effect_is_uncovered(&effect, output, &[incomplete_cover]));
    }

    #[test]
    fn every_disjoint_protocol_mask_must_be_covered() {
        let output = output("test", 1.0);
        let effect = effect(Some(vec![
            Rectangle::new((110, 60).into(), (10, 10).into()),
            Rectangle::new((140, 80).into(), (10, 10).into()),
        ]));
        let first = Rectangle::new((10, 10).into(), (10, 10).into());
        let second = Rectangle::new((40, 30).into(), (10, 10).into());
        assert!(effect_is_uncovered(&effect, output, &[first]));
        assert!(!effect_is_uncovered(&effect, output, &[first, second]));
    }
}
