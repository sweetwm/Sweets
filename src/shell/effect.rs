use std::sync::Arc;

use smithay::{
    backend::renderer::utils::RendererSurfaceStateUserData,
    utils::{Logical, Point, Rectangle, Size},
    wayland::compositor::{SurfaceData, TraversalAction, with_surface_tree_downward},
};

use super::{SceneBlur, SceneSurface};

impl SceneSurface {
    pub(crate) fn retained_protocol_blurs(&self) -> Vec<SceneBlur> {
        let mut effects = Vec::new();
        with_surface_tree_downward(
            &self.surface,
            self.location,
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
                TraversalAction::DoChildren(*location + view.offset)
            },
            |_, states, location| {
                let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                    return;
                };
                let guard = data
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(view) = guard.view() else {
                    return;
                };
                let origin = *location + view.offset;
                let size = view.dst;
                drop(guard);
                if let Some(effect) = self.protocol_blur_at(states, origin, size) {
                    effects.push(effect);
                }
            },
            |_, _, _| true,
        );
        effects
    }

    pub(crate) fn protocol_blur_at(
        &self,
        states: &SurfaceData,
        surface_origin: Point<i32, Logical>,
        surface_size: Size<i32, Logical>,
    ) -> Option<SceneBlur> {
        let config = self.protocol_blur?;
        let region =
            crate::protocol::committed_blur_region_for_render(states, self.protocol_visual_key())?;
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
            .filter_map(|rect| self.clip.map_or(Some(rect), |clip| rect.intersection(clip)))
            .collect::<Vec<_>>();
        let geometry = blur_region_bounds(&rects)?;
        Some(SceneBlur {
            id: region.id,
            commit: region.commit,
            geometry,
            radius: sweets_config::CornerRadius::default(),
            regions: Some(Arc::new(rects)),
            clip: self.rounding,
            mode: config.mode,
            strength: config.strength,
            noise: config.noise,
            alpha: self.opacity,
            alpha_mask: None,
            output_name: self.output_name.clone(),
            special: self.special,
        })
    }

    fn protocol_visual_key(&self) -> u64 {
        let mut key = 0xcbf2_9ce4_8422_2325_u64;
        let mut mix = |value: u64| {
            key ^= value;
            key = key.wrapping_mul(0x100_0000_01b3);
        };
        if let Some(config) = self.protocol_blur {
            mix(u64::from(config.strength.value()));
            mix(u64::from(config.noise.value().to_bits()));
            mix(match config.mode {
                sweets_config::BlurMode::Optimized => 0,
                sweets_config::BlurMode::Scene => 1,
            });
            mix(config.visual_epoch);
        }
        mix(u64::from(self.opacity.to_bits()));
        if let Some(clip) = self.clip {
            mix(1);
            mix_blur_rect(&mut mix, clip);
        }
        if let Some(rounding) = self.rounding {
            mix(2);
            mix_blur_rect(&mut mix, rounding.geometry);
            for radius in rounding.radius.corners() {
                mix(u64::from(radius));
            }
        }
        key
    }
}

fn mix_blur_rect(mix: &mut impl FnMut(u64), rect: Rectangle<i32, Logical>) {
    for value in [rect.loc.x, rect.loc.y, rect.size.w, rect.size.h] {
        mix(value as u32 as u64);
    }
}

fn blur_region_bounds(rects: &[Rectangle<i32, Logical>]) -> Option<Rectangle<i32, Logical>> {
    let first = *rects.first()?;
    let (mut left, mut top) = (first.loc.x, first.loc.y);
    let mut right = left.saturating_add(first.size.w);
    let mut bottom = top.saturating_add(first.size.h);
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
