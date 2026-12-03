use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

use super::super::{geometry::physical_rect_from_rounded_edges, rounding::fitted_radius};
use crate::shell::SceneBlur;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BlurClip {
    pub(super) rect: Rectangle<i32, Physical>,
    pub(super) radius: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct BlurGeometry {
    pub(super) capture: Rectangle<i32, Physical>,
    pub(super) masks: Vec<Rectangle<i32, Physical>>,
    pub(super) mask_radius: [f32; 4],
    pub(super) clip: Option<BlurClip>,
    pub(super) foreground_border_alpha: f32,
}

impl BlurGeometry {
    pub(super) fn for_render(
        effect: &SceneBlur,
        output: Rectangle<i32, Logical>,
        scale: f64,
        expanded_radius: i32,
    ) -> Option<Self> {
        // scene capture stops at the effect owner and relies on texture-edge
        // extension; optimized consumers retain their established draw extent.
        let expansion = match effect.mode {
            sweets_config::BlurMode::Scene => 0,
            sweets_config::BlurMode::Optimized => expanded_radius,
        };
        Self::for_output(effect, output, scale, expansion)
    }

    pub(super) fn for_output(
        effect: &SceneBlur,
        output: Rectangle<i32, Logical>,
        scale: f64,
        expansion: i32,
    ) -> Option<Self> {
        let output_bounds = Rectangle::from_size(output.size.to_physical_precise_round(scale));
        let source = effect
            .regions
            .as_deref()
            .map_or_else(|| vec![effect.geometry], Clone::clone);
        let masks = source
            .into_iter()
            .filter_map(|rect| {
                physical_rect_from_rounded_edges(rect, output, scale).intersection(output_bounds)
            })
            .filter(|rect| !rect.is_empty())
            .collect::<Vec<_>>();
        let mask_bounds = bounds(&masks)?;
        let capture = expanded_clamped(mask_bounds, expansion, output_bounds)?;
        let masks = masks
            .into_iter()
            .map(|mut mask| {
                mask.loc -= capture.loc;
                mask
            })
            .collect();
        let logical_radius = fitted_radius(effect.radius, effect.geometry.size.to_f64());
        let physical_radius = logical_radius.map(|value| value * scale as f32);
        let clip = match effect.clip {
            // a clip that removes the whole effect draws nothing, not an unclipped effect
            Some(clip) => {
                let mut rect = physical_rect_from_rounded_edges(clip.geometry, output, scale)
                    .intersection(output_bounds)
                    .filter(|rect| !rect.is_empty())?;
                rect.loc -= capture.loc;
                let radius = fitted_radius(clip.radius, clip.geometry.size.to_f64())
                    .map(|value| value * scale as f32);
                Some(BlurClip { rect, radius })
            }
            None => None,
        };
        Some(Self {
            capture,
            masks,
            mask_radius: physical_radius,
            clip,
            foreground_border_alpha: 0.0,
        })
    }

    pub(super) fn drawing_radius(&self, radius: [f32; 4]) -> [f32; 4] {
        if self.foreground_border_alpha > 0.0 {
            radius
        } else {
            radius.map(f32::round)
        }
    }
}

fn bounds(rects: &[Rectangle<i32, Physical>]) -> Option<Rectangle<i32, Physical>> {
    let first = *rects.first()?;
    let (left, top, right, bottom) = rects.iter().skip(1).fold(
        (
            first.loc.x,
            first.loc.y,
            first.loc.x.saturating_add(first.size.w),
            first.loc.y.saturating_add(first.size.h),
        ),
        |(left, top, right, bottom), rect| {
            (
                left.min(rect.loc.x),
                top.min(rect.loc.y),
                right.max(rect.loc.x.saturating_add(rect.size.w)),
                bottom.max(rect.loc.y.saturating_add(rect.size.h)),
            )
        },
    );
    Some(Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    ))
}

fn expanded_clamped(
    rect: Rectangle<i32, Physical>,
    expansion: i32,
    bounds: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let expansion = expansion.max(0);
    let location = Point::from((
        rect.loc.x.saturating_sub(expansion),
        rect.loc.y.saturating_sub(expansion),
    ));
    let size = Size::from((
        rect.size.w.saturating_add(expansion.saturating_mul(2)),
        rect.size.h.saturating_add(expansion.saturating_mul(2)),
    ));
    Rectangle::new(location, size).intersection(bounds)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use smithay::utils::Rectangle;

    use super::BlurGeometry;

    fn effect(mode: sweets_config::BlurMode) -> crate::shell::SceneBlur {
        crate::shell::SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: smithay::backend::renderer::element::Id::new(),
            commit: Default::default(),
            geometry: Rectangle::new((30, 20).into(), (40, 30).into()),
            radius: sweets_config::CornerRadius::uniform(12),
            regions: None,
            clip: None,
            mode,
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
    fn scene_capture_is_owner_bounded_while_optimized_geometry_stays_expanded() {
        let output = Rectangle::new((0, 0).into(), (100, 80).into());
        let scene =
            BlurGeometry::for_render(&effect(sweets_config::BlurMode::Scene), output, 1.0, 12)
                .expect("scene effect intersects the output");
        let optimized =
            BlurGeometry::for_render(&effect(sweets_config::BlurMode::Optimized), output, 1.0, 12)
                .expect("optimized effect intersects the output");

        assert_eq!(
            scene.capture,
            Rectangle::new((30, 20).into(), (40, 30).into())
        );
        assert_eq!(scene.masks[0], Rectangle::from_size((40, 30).into()));
        assert_eq!(
            optimized.capture,
            Rectangle::new((18, 8).into(), (64, 54).into())
        );
        assert_eq!(
            optimized.masks[0],
            Rectangle::new((12, 12).into(), (40, 30).into())
        );
    }

    #[test]
    fn capture_expansion_is_clipped_to_the_output_and_mask_stays_local() {
        let effect = crate::shell::SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: smithay::backend::renderer::element::Id::new(),
            commit: Default::default(),
            geometry: Rectangle::new((90, 40).into(), (30, 30).into()),
            radius: sweets_config::CornerRadius::uniform(12),
            regions: None,
            clip: None,
            mode: sweets_config::BlurMode::Scene,
            strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 1.0,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        let geometry = BlurGeometry::for_output(
            &effect,
            Rectangle::new((0, 0).into(), (100, 80).into()),
            1.0,
            20,
        )
        .expect("the effect intersects the output");
        assert_eq!(
            geometry.capture,
            Rectangle::new((70, 20).into(), (30, 60).into())
        );
        assert_eq!(
            geometry.masks[0],
            Rectangle::new((20, 20).into(), (10, 30).into())
        );
        assert_eq!(geometry.mask_radius, [12.0; 4]);
    }

    #[test]
    fn off_output_effect_has_no_resource_geometry() {
        assert!(
            BlurGeometry::for_output(
                &crate::shell::SceneBlur {
                    snapshot_alpha: None,
                    snapshot_owner: None,
                    id: smithay::backend::renderer::element::Id::new(),
                    commit: Default::default(),
                    geometry: Rectangle::new((120, 10).into(), (20, 20).into()),
                    radius: sweets_config::CornerRadius::default(),
                    regions: None,
                    clip: None,
                    mode: sweets_config::BlurMode::Scene,
                    strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
                    finish: sweets_config::BlurFinish::DEFAULT,
                    alpha: 1.0,
                    alpha_mask: None,
                    output_name: "test".to_owned(),
                    exclusive_output: false,
                    special: false,
                },
                Rectangle::new((0, 0).into(), (100, 80).into()),
                1.0,
                20,
            )
            .is_none()
        );
    }

    #[test]
    fn exact_regions_share_one_capture_and_keep_the_compositor_clip() {
        let effect = crate::shell::SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: smithay::backend::renderer::element::Id::new(),
            commit: Default::default(),
            geometry: Rectangle::new((10, 20).into(), (80, 60).into()),
            radius: sweets_config::CornerRadius::default(),
            regions: Some(Arc::new(vec![
                Rectangle::new((10, 20).into(), (20, 20).into()),
                Rectangle::new((70, 60).into(), (20, 20).into()),
            ])),
            clip: Some(crate::shell::SceneRounding {
                geometry: Rectangle::new((5, 15).into(), (90, 70).into()),
                radius: sweets_config::CornerRadius::uniform(8),
            }),
            mode: sweets_config::BlurMode::Scene,
            strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 0.75,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        let geometry = BlurGeometry::for_output(
            &effect,
            Rectangle::new((0, 0).into(), (100, 100).into()),
            1.0,
            5,
        )
        .expect("the disjoint masks intersect the output");
        assert_eq!(
            geometry.capture,
            Rectangle::new((5, 15).into(), (90, 70).into())
        );
        assert_eq!(
            geometry.masks,
            vec![
                Rectangle::new((5, 5).into(), (20, 20).into()),
                Rectangle::new((65, 45).into(), (20, 20).into()),
            ]
        );
        assert_eq!(
            geometry.clip,
            Some(super::BlurClip {
                rect: Rectangle::new((0, 0).into(), (90, 70).into()),
                radius: [8.0; 4],
            })
        );
    }

    #[test]
    fn fractional_capture_expansion_clips_independently_at_every_output_edge() {
        let output = Rectangle::new((200, 100).into(), (120, 80).into());
        for (effect_geometry, expected) in [
            (
                Rectangle::new((200, 120).into(), (10, 20).into()),
                Rectangle::new((0, 18).into(), (27, 54).into()),
            ),
            (
                Rectangle::new((310, 120).into(), (10, 20).into()),
                Rectangle::new((153, 18).into(), (27, 54).into()),
            ),
            (
                Rectangle::new((220, 100).into(), (20, 10).into()),
                Rectangle::new((18, 0).into(), (54, 27).into()),
            ),
            (
                Rectangle::new((220, 170).into(), (20, 10).into()),
                Rectangle::new((18, 93).into(), (54, 27).into()),
            ),
        ] {
            let effect = crate::shell::SceneBlur {
                snapshot_alpha: None,
                snapshot_owner: None,
                id: smithay::backend::renderer::element::Id::new(),
                commit: Default::default(),
                geometry: effect_geometry,
                radius: sweets_config::CornerRadius::default(),
                regions: None,
                clip: None,
                mode: sweets_config::BlurMode::Scene,
                strength: sweets_config::BlurStrength::new(8).expect("valid strength"),
                finish: sweets_config::BlurFinish::DEFAULT,
                alpha: 1.0,
                alpha_mask: None,
                output_name: "test".to_owned(),
                exclusive_output: false,
                special: false,
            };
            assert_eq!(
                BlurGeometry::for_output(&effect, output, 1.5, 12)
                    .expect("edge effect intersects")
                    .capture,
                expected
            );
        }
    }
}
