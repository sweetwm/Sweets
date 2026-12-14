//! primary-plane facts from the prepared scene, including actual opaque coverage
use smithay::{
    backend::renderer::element::{Element, Kind},
    utils::{Logical, Physical, Rectangle, Scale, Size},
};

mod tearing;
pub(crate) use tearing::{TearingCandidate, TearingIntent};

use super::{SceneRenderElement, surface_tree_constant_alpha_is_opaque};
use crate::shell::SceneElement;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PrimaryPlaneScene {
    pub(crate) single_surface: bool,
    pub(crate) compositor_opacity_opaque: bool,
    pub(crate) constant_alpha_opaque: bool,
    pub(crate) has_effect: bool,
}

impl PrimaryPlaneScene {
    pub(crate) fn inspect(
        scene: &[SceneElement],
        rendered: &[SceneRenderElement],
        name: &str,
        geometry: Rectangle<i32, Logical>,
        scale: f64,
        size: Size<i32, Physical>,
    ) -> Self {
        let mut visible = scene
            .iter()
            .filter(|element| element.visible_on_output(name, geometry));
        let first = visible.next();
        let compositor_opacity_opaque = first.is_none_or(|element| match element {
            SceneElement::Surface(surface) => surface.opacity >= 1.0,
            _ => true,
        });
        let constant_alpha_opaque = first.is_none_or(|element| match element {
            SceneElement::Surface(surface) => {
                surface_tree_constant_alpha_is_opaque(&surface.surface)
            }
            _ => true,
        });
        let has_effect = first.is_some_and(SceneElement::has_framebuffer_effect)
            || visible.any(SceneElement::has_framebuffer_effect);
        let bounds = Rectangle::from_size(size);
        let scale = Scale::from(scale);
        // Cursor-plane suitability stays with Smithay. Damage-only elements draw
        // no pixels; neither belongs to the primary client-surface count.
        let first_drawn = rendered.iter().find(|element| {
            element.kind() != Kind::Cursor
                && !matches!(element, SceneRenderElement::Damage(_))
                && element.geometry(scale).overlaps(bounds)
        });
        let single_surface = first_drawn.is_some_and(|element| {
            matches!(
                element,
                SceneRenderElement::Surface(_)
                    | SceneRenderElement::ClippedSurface(_)
                    | SceneRenderElement::FullDamageClippedSurface(_)
            ) && covers_output(element, scale, bounds)
        });
        let result = Self {
            single_surface,
            compositor_opacity_opaque,
            constant_alpha_opaque,
            has_effect,
        };
        // a dedicated debug target keeps this opt-in in release builds, which
        // compile out trace events. Ordinary `sweets=debug` stays frame-quiet
        tracing::debug!(
            target: "diagnostics::sweets::primary_scene",
            output = name,
            ?result,
            raw_elements = scene
                .iter()
                .filter(|element| element.visible_on_output(name, geometry))
                .count(),
            "inspected primary-plane scene"
        );
        result
    }
}

fn covers_output(
    element: &impl Element,
    scale: Scale<f64>,
    bounds: Rectangle<i32, Physical>,
) -> bool {
    let geometry = element.geometry(scale);
    if !geometry.contains_rect(bounds) {
        return false;
    }
    let local = Rectangle::new(bounds.loc - geometry.loc, bounds.size);
    // Element opaque regions are element-local, matching Smithay's DRM
    // occlusion pass at the pinned revision. An opaque full-output client hides
    // everything below it, including shadows spilling from another monitor
    let opaque = element.opaque_regions(scale);
    match &*opaque {
        [] => false,
        [region] => region.contains_rect(local),
        _ => Rectangle::subtract_rects_many([local], opaque).is_empty(),
    }
}

#[cfg(test)]
mod tests;
