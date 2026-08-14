use std::sync::{Arc, Mutex};

use smithay::{
    backend::renderer::{
        element::Id,
        utils::{CommitCounter, RendererSurfaceStateUserData},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size},
    wayland::compositor::{SurfaceData, TraversalAction, with_states, with_surface_tree_downward},
};

use super::{SceneBlur, SceneProtocolBlur, SceneSurface};

pub(super) const fn popup_blur_alpha(_content_opacity: sweets_config::ViewOpacity) -> f32 {
    // Backdrop blur filters the scene below the popup. Attenuating it with the
    // popup content multiplier would mix the original sharp scene back in.
    1.0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PopupBlurParameters {
    mode: sweets_config::BlurMode,
    strength: sweets_config::BlurStrength,
    noise: sweets_config::BlurNoise,
    alpha_bits: u32,
    radius: sweets_config::CornerRadius,
}

#[derive(Debug)]
struct PopupBlurVisual(Mutex<PopupBlurVisualInner>);

#[derive(Debug)]
struct PopupBlurVisualInner {
    id: Id,
    commit: CommitCounter,
    parameters: Option<PopupBlurParameters>,
}

impl Default for PopupBlurVisual {
    fn default() -> Self {
        Self(Mutex::new(PopupBlurVisualInner {
            id: Id::new(),
            commit: CommitCounter::default(),
            parameters: None,
        }))
    }
}

pub(super) fn popup_blur_element(
    surface: &WlSurface,
    config: Option<SceneProtocolBlur>,
    geometry: Rectangle<i32, Logical>,
    output_name: &str,
    special: bool,
) -> Option<SceneBlur> {
    with_states(surface, |states| {
        let Some(config) = config else {
            if let Some(visual) = states.data_map.get::<PopupBlurVisual>() {
                let mut inner = visual
                    .0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if inner.parameters.take().is_some() {
                    inner.commit.increment();
                }
            }
            return None;
        };
        let parameters = PopupBlurParameters {
            mode: config.mode,
            strength: config.strength,
            noise: config.noise,
            alpha_bits: config.alpha.to_bits(),
            radius: config.radius,
        };
        let visual = states
            .data_map
            .get_or_insert_threadsafe(PopupBlurVisual::default);
        let mut inner = visual
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inner.parameters != Some(parameters) {
            inner.parameters = Some(parameters);
            inner.commit.increment();
        }
        Some(SceneBlur {
            id: inner.id.clone(),
            commit: inner.commit,
            geometry,
            radius: parameters.radius,
            regions: None,
            clip: None,
            mode: parameters.mode,
            strength: parameters.strength,
            noise: parameters.noise,
            alpha: f32::from_bits(parameters.alpha_bits),
            alpha_mask: None,
            output_name: output_name.to_owned(),
            special,
        })
    })
}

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
            .filter_map(|rect| {
                self.visual_scale
                    .map_or(Some(rect), |scale| scale.project_rect(rect))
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
            clip: self.rounding.or_else(|| {
                self.visibility
                    .filter(|_| !config.radius.is_zero())
                    .map(|geometry| super::SceneRounding {
                        geometry,
                        radius: config.radius,
                    })
            }),
            mode: config.mode,
            strength: config.strength,
            noise: config.noise,
            alpha: config.alpha,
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
            mix(u64::from(config.alpha.to_bits()));
            for radius in config.radius.corners() {
                mix(u64::from(radius));
            }
        }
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

#[cfg(test)]
mod tests {
    use super::popup_blur_alpha;

    #[test]
    fn popup_content_opacity_does_not_attenuate_backdrop_blur() {
        for opacity in [0.0, 0.8, 1.0] {
            let opacity = sweets_config::ViewOpacity::new(opacity).expect("valid opacity");
            assert_eq!(popup_blur_alpha(opacity), 1.0);
        }
    }
}
