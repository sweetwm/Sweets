use std::{
    cell::OnceCell,
    sync::{Arc, Mutex},
};

use smithay::{
    backend::renderer::{
        element::Id,
        utils::{CommitCounter, RendererSurfaceStateUserData},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size},
    wayland::compositor::{SurfaceData, TraversalAction, with_states, with_surface_tree_downward},
};

use crate::layout::LayoutRect;
use crate::shell::{SceneBlur, SceneProtocolBlur, SceneSurface};

pub(in crate::shell) fn backdrop_blur_alpha(
    _content_opacity: sweets_config::ViewOpacity,
    drag: sweets_config::ViewOpacity,
) -> f32 {
    drag.value()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PopupBlurParameters {
    mode: sweets_config::BlurMode,
    strength: sweets_config::BlurStrength,
    finish: sweets_config::BlurFinish,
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

pub(in crate::shell) fn popup_blur_element(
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
            finish: config.finish,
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
            snapshot_alpha: None,
            snapshot_owner: None,
            id: inner.id.clone(),
            commit: inner.commit,
            geometry,
            radius: parameters.radius,
            regions: None,
            clip: None,
            mode: parameters.mode,
            strength: parameters.strength,
            finish: parameters.finish,
            alpha: f32::from_bits(parameters.alpha_bits),
            alpha_mask: None,
            output_name: output_name.to_owned(),
            exclusive_output: false,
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
            .filter_map(|rect| self.clip.map_or(Some(rect), |clip| rect.intersection(clip)))
            .collect::<Vec<_>>();
        let geometry = blur_region_bounds(&rects)?;
        Some(SceneBlur {
            snapshot_alpha: config.snapshot_alpha,
            snapshot_owner: None,
            id: region.id,
            commit: region.commit,
            geometry,
            radius: sweets_config::CornerRadius::default(),
            regions: Some(Arc::new(rects)),
            clip: self.rounding.or_else(|| {
                self.visibility
                    .filter(|_| !config.radius.is_zero())
                    .map(|geometry| crate::shell::SceneRounding {
                        geometry,
                        radius: config.radius,
                    })
            }),
            mode: config.mode,
            strength: config.strength,
            finish: config.finish,
            alpha: config.alpha,
            alpha_mask: None,
            output_name: self.output_name.clone(),
            exclusive_output: self.exclusive_output,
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
            let finish = config.finish;
            for value in [
                finish.noise().value(),
                finish.saturation(),
                finish.brightness(),
                finish.contrast(),
            ] {
                mix(u64::from(value.to_bits()));
            }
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

impl SceneBlur {
    /// project one destination protocol effect through the same target-to-current
    /// geometry transform as an isolated resize snapshot.
    pub(crate) fn projected_resize(
        mut self,
        target: LayoutRect,
        current: LayoutRect,
        current_radius: sweets_config::CornerRadius,
    ) -> Option<Self> {
        let target = Rectangle::new(target.location.into(), target.size.into());
        let current = Rectangle::new(current.location.into(), current.size.into());
        if target.is_empty() || current.is_empty() {
            return None;
        }

        if let Some(regions) = self.regions.as_deref() {
            let regions = regions
                .iter()
                .filter_map(|region| project_resize_rect(*region, target, current))
                .filter(|region| !region.is_empty())
                .collect::<Vec<_>>();
            self.geometry = blur_region_bounds(&regions)?;
            self.regions = Some(Arc::new(regions));
        } else {
            self.geometry = project_resize_rect(self.geometry, target, current)?;
            self.radius = current_radius;
        }
        self.clip = self.clip.and_then(|clip| {
            project_resize_rect(clip.geometry, target, current).map(|geometry| {
                crate::shell::SceneRounding {
                    geometry,
                    radius: current_radius,
                }
            })
        });
        Some(self)
    }
}

/// retains the protocol effect geometry admitted with one synchronized visual transition
#[derive(Default)]
pub(in crate::shell) struct RetainedProtocolBlurs(OnceCell<Vec<SceneBlur>>);

impl RetainedProtocolBlurs {
    /// the regions are kept from the first frame, but the alpha is the live
    /// one, so a drag step ending mid-transition reaches the backdrop on time
    pub(in crate::shell) fn resolve(
        &self,
        candidate: Vec<SceneBlur>,
        live_alpha: Option<f32>,
    ) -> Vec<SceneBlur> {
        let mut effects = self.0.get_or_init(|| candidate).clone();
        if let Some(alpha) = live_alpha {
            for effect in &mut effects {
                effect.alpha = alpha;
            }
        }
        effects
    }
}

fn project_resize_rect(
    rect: Rectangle<i32, Logical>,
    target: Rectangle<i32, Logical>,
    current: Rectangle<i32, Logical>,
) -> Option<Rectangle<i32, Logical>> {
    let rect = rect.intersection(target)?;
    let left = project_resize_edge(
        rect.loc.x,
        target.loc.x,
        target.size.w,
        current.loc.x,
        current.size.w,
    )?;
    let top = project_resize_edge(
        rect.loc.y,
        target.loc.y,
        target.size.h,
        current.loc.y,
        current.size.h,
    )?;
    let right = project_resize_edge(
        rect.loc.x.saturating_add(rect.size.w),
        target.loc.x,
        target.size.w,
        current.loc.x,
        current.size.w,
    )?;
    let bottom = project_resize_edge(
        rect.loc.y.saturating_add(rect.size.h),
        target.loc.y,
        target.size.h,
        current.loc.y,
        current.size.h,
    )?;
    Some(Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    ))
}

fn project_resize_edge(
    edge: i32,
    target_origin: i32,
    target_extent: i32,
    current_origin: i32,
    current_extent: i32,
) -> Option<i32> {
    if target_extent <= 0 || current_extent <= 0 {
        return None;
    }
    let offset = i64::from(edge.saturating_sub(target_origin));
    let numerator = offset.saturating_mul(i64::from(current_extent));
    let scaled = numerator.saturating_add(i64::from(target_extent) / 2) / i64::from(target_extent);
    i32::try_from(i64::from(current_origin).saturating_add(scaled)).ok()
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
    use std::sync::Arc;

    use smithay::{backend::renderer::element::Id, utils::Rectangle};

    use super::{RetainedProtocolBlurs, SceneBlur, backdrop_blur_alpha};
    use crate::layout::LayoutRect;

    #[test]
    fn only_a_drag_attenuates_backdrop_blur() {
        let opacity = |value| sweets_config::ViewOpacity::new(value).expect("valid opacity");
        for content in [0.0, 0.8, 1.0] {
            assert_eq!(
                backdrop_blur_alpha(opacity(content), sweets_config::ViewOpacity::OPAQUE),
                1.0
            );
        }
        for content in [0.0, 0.8, 1.0] {
            assert_eq!(backdrop_blur_alpha(opacity(content), opacity(0.7)), 0.7);
        }
    }

    #[test]
    fn transition_retains_the_first_protocol_region_but_takes_the_live_alpha() {
        let retained = RetainedProtocolBlurs::default();
        let covering = test_blur(Rectangle::new((10, 20).into(), (600, 400).into()));
        let superseded = test_blur(Rectangle::new((10, 20).into(), (600, 180).into()));

        let first = retained.resolve(vec![covering.clone()], Some(0.7));
        assert_eq!(first[0].geometry, covering.geometry);
        assert_eq!(first[0].alpha, 0.7);

        // a drag step that ends mid-transition must reach the kept region
        let later = retained.resolve(vec![superseded], Some(1.0));
        assert_eq!(later[0].geometry, covering.geometry);
        assert_eq!(later[0].alpha, 1.0);
    }

    #[test]
    fn protocol_masks_follow_the_intermediate_resize_geometry() {
        let effect = SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry: Rectangle::new((110, 220).into(), (100, 50).into()),
            radius: sweets_config::CornerRadius::default(),
            regions: Some(Arc::new(vec![
                Rectangle::new((110, 220).into(), (20, 10).into()),
                Rectangle::new((190, 260).into(), (20, 10).into()),
            ])),
            clip: Some(crate::shell::SceneRounding {
                geometry: Rectangle::new((110, 220).into(), (100, 50).into()),
                radius: sweets_config::CornerRadius::uniform(8),
            }),
            mode: sweets_config::BlurMode::Scene,
            strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 1.0,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        let radius = sweets_config::CornerRadius::uniform(16);
        let projected = effect
            .projected_resize(
                LayoutRect::new((110, 220), (100, 50)),
                LayoutRect::new((20, 40), (200, 100)),
                radius,
            )
            .expect("visible projected effect");

        assert_eq!(
            projected.regions.as_deref().map(Vec::as_slice),
            Some(
                [
                    Rectangle::new((20, 40).into(), (40, 20).into()),
                    Rectangle::new((180, 120).into(), (40, 20).into()),
                ]
                .as_slice()
            )
        );
        assert_eq!(
            projected.geometry,
            Rectangle::new((20, 40).into(), (200, 100).into())
        );
        assert_eq!(
            projected.clip.map(|clip| (clip.geometry, clip.radius)),
            Some((Rectangle::new((20, 40).into(), (200, 100).into()), radius))
        );
    }

    #[test]
    fn resize_projection_keeps_shared_mask_edges_identical() {
        let left = super::project_resize_rect(
            Rectangle::new((0, 0).into(), (1, 3).into()),
            Rectangle::new((0, 0).into(), (3, 3).into()),
            Rectangle::new((10, 20).into(), (5, 7).into()),
        )
        .expect("left projection");
        let right = super::project_resize_rect(
            Rectangle::new((1, 0).into(), (2, 3).into()),
            Rectangle::new((0, 0).into(), (3, 3).into()),
            Rectangle::new((10, 20).into(), (5, 7).into()),
        )
        .expect("right projection");

        assert_eq!(left.loc.x.saturating_add(left.size.w), right.loc.x);
        assert_eq!(right.loc.x.saturating_add(right.size.w), 15);
    }

    fn test_blur(geometry: Rectangle<i32, smithay::utils::Logical>) -> SceneBlur {
        SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry,
            radius: sweets_config::CornerRadius::default(),
            regions: Some(Arc::new(vec![geometry])),
            clip: None,
            mode: sweets_config::BlurMode::Scene,
            strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 1.0,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        }
    }
}
