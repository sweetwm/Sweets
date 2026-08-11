use std::sync::Arc;

use smithay::{
    backend::renderer::{
        element::{Kind, surface::WaylandSurfaceRenderElement},
        gles::GlesRenderer,
        utils::RendererSurfaceStateUserData,
    },
    utils::{Logical, Physical, Point, Rectangle, Scale},
    wayland::compositor::{TraversalAction, with_surface_tree_downward},
};

use crate::{
    protocol::committed_blur_region_for_render,
    shell::{SceneBlur, SceneSurface},
};

use super::blur;

pub(super) struct SurfaceTreeNode {
    pub(super) surface: WaylandSurfaceRenderElement<GlesRenderer>,
    pub(super) blur: Option<blur::BlurRenderElement>,
}

#[derive(Clone, Copy)]
struct TreeLocation {
    physical: Point<f64, Physical>,
    logical: Point<i32, Logical>,
}

pub(super) fn render(
    renderer: &mut GlesRenderer,
    scene: &SceneSurface,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    optimized: Option<&blur::PreparedOptimizedBlur>,
) -> Vec<SurfaceTreeNode> {
    let logical = scene.location - output_geometry.loc;
    let physical: Point<i32, Physical> = logical.to_physical_precise_round(output_scale);
    let initial = TreeLocation {
        physical: physical.to_f64(),
        logical,
    };
    let scale = Scale::from(output_scale);
    let mut nodes = Vec::new();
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
            let mut next = *location;
            next.physical += view.offset.to_f64().to_physical(scale);
            next.logical += view.offset;
            TraversalAction::DoChildren(next)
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
            let mut location = *location;
            location.physical += view.offset.to_f64().to_physical(scale);
            location.logical += view.offset;
            drop(guard);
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
            let effect = protocol_blur(
                states,
                scene,
                location.logical + output_geometry.loc,
                element.view().dst,
            )
            .and_then(|effect| {
                blur::render_element(renderer, &effect, output_geometry, output_scale, optimized)
            });
            nodes.push(SurfaceTreeNode {
                surface: element,
                blur: effect,
            });
        },
        |_, _, _| true,
    );
    nodes
}

fn protocol_blur(
    states: &smithay::wayland::compositor::SurfaceData,
    scene: &SceneSurface,
    surface_origin: Point<i32, Logical>,
    surface_size: smithay::utils::Size<i32, Logical>,
) -> Option<SceneBlur> {
    let config = scene.protocol_blur?;
    let key = visual_key(scene);
    let region = committed_blur_region_for_render(states, key)?;
    if region.rects.is_empty() {
        return None;
    }
    let surface_bounds = Rectangle::from_size(surface_size);
    let rects = region
        .rects
        .iter()
        .filter_map(|rect| rect.intersection(surface_bounds))
        .map(|mut rect| {
            rect.loc += surface_origin;
            rect
        })
        .filter_map(|rect| {
            scene
                .clip
                .map_or(Some(rect), |clip| rect.intersection(clip))
        })
        .collect::<Vec<_>>();
    let geometry = bounds(&rects)?;
    Some(SceneBlur {
        id: region.id,
        commit: region.commit,
        geometry,
        radius: sweets_config::CornerRadius::default(),
        regions: Some(Arc::new(rects)),
        clip: scene.rounding,
        mode: config.mode,
        strength: config.strength,
        noise: config.noise,
        alpha: scene.opacity,
        output_name: scene.output_name.clone(),
        special: scene.special,
    })
}

fn visual_key(scene: &SceneSurface) -> u64 {
    let mut key = 0xcbf2_9ce4_8422_2325_u64;
    let mut mix = |value: u64| {
        key ^= value;
        key = key.wrapping_mul(0x100_0000_01b3);
    };
    if let Some(config) = scene.protocol_blur {
        mix(u64::from(config.strength.value()));
        mix(u64::from(config.noise.value().to_bits()));
        mix(match config.mode {
            sweets_config::BlurMode::Optimized => 0,
            sweets_config::BlurMode::Scene => 1,
        });
        mix(config.visual_epoch);
    }
    mix(u64::from(scene.opacity.to_bits()));
    if let Some(clip) = scene.clip {
        mix(1);
        mix_rect(&mut mix, clip);
    }
    if let Some(rounding) = scene.rounding {
        mix(2);
        mix_rect(&mut mix, rounding.geometry);
        for radius in rounding.radius.corners() {
            mix(u64::from(radius));
        }
    }
    key
}

fn mix_rect(mix: &mut impl FnMut(u64), rect: Rectangle<i32, Logical>) {
    for value in [rect.loc.x, rect.loc.y, rect.size.w, rect.size.h] {
        mix(value as u32 as u64);
    }
}

fn bounds(rects: &[Rectangle<i32, Logical>]) -> Option<Rectangle<i32, Logical>> {
    let first = *rects.first()?;
    let mut left = first.loc.x;
    let mut top = first.loc.y;
    let mut right = first.loc.x.saturating_add(first.size.w);
    let mut bottom = first.loc.y.saturating_add(first.size.h);
    for rect in &rects[1..] {
        left = left.min(rect.loc.x);
        top = top.min(rect.loc.y);
        right = right.max(rect.loc.x.saturating_add(rect.size.w));
        bottom = bottom.max(rect.loc.y.saturating_add(rect.size.h));
    }
    Some(Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    ))
}
