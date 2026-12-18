use smithay::{
    backend::renderer::{
        element::{Kind, surface::WaylandSurfaceRenderElement},
        gles::GlesRenderer,
        utils::{Buffer as RendererBuffer, RendererSurfaceStateUserData},
    },
    utils::{Logical, Physical, Point, Rectangle, Scale},
    wayland::{
        alpha_modifier::AlphaModifierSurfaceCachedState,
        compositor::{TraversalAction, with_surface_tree_downward},
    },
};

use crate::shell::SceneSurface;

use super::{
    blur,
    color::{ColorSurfaceElement, ConvertPrograms, conversion_tag},
};
use crate::{color::description::ColorTarget, protocol::color_management::committed_description};

pub(super) struct SurfaceTreeNode {
    pub(super) surface: ColorSurfaceElement,
    pub(super) snapshot_alpha: Option<f32>,
    pub(super) blur: Option<blur::BlurRenderElement>,
    pub(super) blur_source: Option<crate::shell::SceneBlur>,
}

pub(super) struct SnapshotSurfaceTree {
    pub(super) nodes: Vec<SurfaceTreeNode>,
    pub(super) buffers: Vec<RendererBuffer>,
}

#[derive(Clone, Copy)]
pub(super) struct TreeLocation {
    pub(super) physical: Point<f64, Physical>,
    pub(super) logical: Point<i32, Logical>,
}

impl TreeLocation {
    pub(super) fn new(logical: Point<i32, Logical>, scale: Scale<f64>) -> Self {
        Self {
            physical: logical.to_f64().to_physical(scale),
            logical,
        }
    }

    pub(super) fn offset(self, offset: Point<i32, Logical>, scale: Scale<f64>) -> Self {
        Self {
            physical: self.physical + offset.to_f64().to_physical(scale),
            logical: self.logical + offset,
        }
    }
}

pub(super) fn render(
    renderer: &mut GlesRenderer,
    scene: &SceneSurface,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    optimized: Option<&blur::PreparedOptimizedBlur>,
    target: ColorTarget,
) -> Vec<SurfaceTreeNode> {
    render_internal(
        renderer,
        scene,
        output_geometry,
        output_scale,
        optimized,
        target,
        false,
    )
    .nodes
}

pub(super) fn snapshot(
    renderer: &mut GlesRenderer,
    scene: &SceneSurface,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
) -> SnapshotSurfaceTree {
    // snapshots are 8-bit offscreen buffers, so they take the SDR target
    render_internal(
        renderer,
        scene,
        output_geometry,
        output_scale,
        None,
        ColorTarget::Sdr,
        true,
    )
}

fn render_internal(
    renderer: &mut GlesRenderer,
    scene: &SceneSurface,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    optimized: Option<&blur::PreparedOptimizedBlur>,
    target: ColorTarget,
    retain_buffers: bool,
) -> SnapshotSurfaceTree {
    let scale = Scale::from(output_scale);
    // Keep the root's fractional phase until Smithay rounds the surface endpoints.
    let initial = TreeLocation::new(scene.location - output_geometry.loc, scale);
    let mut nodes = Vec::new();
    let mut buffers = Vec::new();
    with_surface_tree_downward(
        &scene.surface,
        initial,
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
            if retain_buffers && let Some(buffer) = guard.buffer().cloned() {
                buffers.push(buffer);
            }
            let location = location.offset(view.offset, scale);
            drop(guard);
            let snapshot_alpha = scene.snapshot_opacity.map(|opacity| {
                let mut modifier = states.cached_state.get::<AlphaModifierSurfaceCachedState>();
                opacity * modifier.current().multiplier_f32().unwrap_or(1.0)
            });
            let element = match WaylandSurfaceRenderElement::from_surface(
                renderer,
                surface,
                states,
                location.physical,
                scene.opacity,
                Kind::Unspecified,
            ) {
                Ok(Some(element)) => element,
                Ok(None) => return,
                Err(error) => {
                    tracing::warn!(%error, "failed to import a surface-tree buffer");
                    return;
                }
            };
            let element = match committed_description(states)
                .filter(|record| !record.description.is_identity())
                .and_then(|record| Some((record.id, record.description.conversion(target)?)))
            {
                Some((record, conversion)) => ColorSurfaceElement::converted(
                    element,
                    conversion_tag(record, target),
                    conversion,
                    ConvertPrograms::get(renderer).map(|programs| programs.plain),
                ),
                None => ColorSurfaceElement::plain(element),
            };
            let blur_source = scene.protocol_blur_at(
                states,
                location.logical + output_geometry.loc,
                element.inner().view().dst,
            );
            let effect = blur_source.as_ref().and_then(|effect| {
                blur::render_element(
                    renderer,
                    effect,
                    output_geometry,
                    output_scale,
                    optimized,
                    None,
                )
            });
            nodes.push(SurfaceTreeNode {
                surface: element,
                snapshot_alpha,
                blur: effect,
                blur_source,
            });
        },
        |_, _, _| true,
    );
    SnapshotSurfaceTree { nodes, buffers }
}
