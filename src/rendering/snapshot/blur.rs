use smithay::{
    backend::renderer::{
        element::utils::{Relocate, RelocateRenderElement},
        gles::GlesRenderer,
    },
    utils::{Physical, Point},
};

use crate::{
    rendering::{
        SceneRenderElement,
        blur::{PreparedOptimizedBlur, render_element},
    },
    shell::SceneBlur,
};

use super::SnapshotOutputSpace;

/// A popup backdrop retained in its parent image.
#[derive(Clone)]
pub(super) struct CachedBlur {
    effect: SceneBlur,
    optimized: Option<PreparedOptimizedBlur>,
    offset: Point<i32, Physical>,
}

impl CachedBlur {
    /// keeps the effect and its prepared optimized source together
    pub(super) fn new(effect: &SceneBlur, optimized: Option<&PreparedOptimizedBlur>) -> Self {
        let mut effect = effect.clone();
        effect.alpha = effect.snapshot_alpha.take().unwrap_or(effect.alpha);
        Self {
            effect,
            optimized: optimized.cloned(),
            offset: (0, 0).into(),
        }
    }

    /// moves the backdrop by the same physical offset as its retained pixels
    pub(super) fn translate(&mut self, offset: Point<i32, Physical>) {
        self.offset += offset;
    }

    /// whether omitting this backdrop would change visible retained content
    pub(super) fn visible_on(&self, target: &SnapshotOutputSpace) -> bool {
        crate::rendering::blur::visible_masks(&self.effect, target.geometry(), target.scale())
            .is_some_and(|masks| {
                let bounds = crate::rendering::geometry::physical_rect_from_rounded_edges(
                    target.geometry(),
                    target.geometry(),
                    target.scale(),
                );
                masks.into_iter().any(|mut mask| {
                    mask.loc += self.offset;
                    mask.overlaps(bounds)
                })
            })
    }

    // The displayed backdrop can outlive the surface it sampled.
    pub(super) fn excluded_from(&self, capture: bool) -> bool {
        capture && self.effect.mode == sweets_config::BlurMode::Optimized
    }

    /// recreates the effect at the close's current opacity
    pub(super) fn render(
        &self,
        renderer: &mut GlesRenderer,
        target: &SnapshotOutputSpace,
        fade: f32,
    ) -> Option<SceneRenderElement> {
        let mut effect = self.effect.clone();
        effect.alpha *= fade;
        effect.output_name = target.name().to_owned();
        render_element(
            renderer,
            &effect,
            target.geometry(),
            target.scale(),
            self.optimized.as_ref(),
            None,
            None,
        )
        .map(|element| {
            RelocateRenderElement::from_element(element, self.offset, Relocate::Relative).into()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::CachedBlur;
    use crate::{
        desktop::ViewId,
        rendering::{
            snapshot::{CachedRenderElement, CachedSnapshot, SnapshotOutputSpace, ViewImageCache},
            upload::FillPixel,
        },
        shell::{ImageId, SceneBlur},
    };
    use smithay::{
        backend::renderer::{Color32F, element::Id},
        utils::Rectangle,
    };

    #[test]
    fn a_missing_visible_backdrop_rejects_the_whole_image_but_an_offscreen_one_does_not() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; retained backdrop lab skipped");
            return;
        };
        let bounds = Rectangle::new((0, 0).into(), (10, 10).into());
        let effect = SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry: bounds,
            radius: Default::default(),
            regions: None,
            clip: None,
            mode: sweets_config::BlurMode::Optimized,
            strength: sweets_config::BlurStrength::new(3).expect("valid strength"),
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 1.0,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        let image = ImageId::View(ViewId::for_test(1));
        let cache = ViewImageCache::new(false);
        let space = SnapshotOutputSpace::new("test", bounds, 1.0);
        cache.snapshots.borrow_mut().insert(
            image,
            CachedSnapshot {
                elements: vec![
                    CachedRenderElement::Solid {
                        id: Id::new(),
                        commit: Default::default(),
                        color: Color32F::new(1.0, 0.0, 0.0, 1.0),
                        alpha: 1.0,
                        clip: Rectangle::new((0, 0).into(), (10, 10).into()),
                        geometry: Rectangle::new((0, 0).into(), (10, 10).into()),
                        logical_size: bounds.size,
                        rounding: None,
                    },
                    CachedRenderElement::Blur(Box::new(CachedBlur::new(&effect, None))),
                ],
                space: Some(space.clone()),
                has_content: true,
                ..Default::default()
            },
        );
        let fill = FillPixel::new();
        assert!(
            cache
                .render(&mut renderer, image, 1.0, &space, &fill, false)
                .is_none()
        );
        assert_eq!(
            cache
                .render(&mut renderer, image, 1.0, &space, &fill, true)
                .expect("redaction keeps the pixels and omits the display backdrop")
                .len(),
            1
        );
        let frozen = cache
            .freeze_layer(&mut renderer, image, &space, &fill)
            .expect("pixels freeze");
        assert!(
            frozen
                .render(&mut renderer, &space, 1.0, (0, 0).into(), false)
                .is_none()
        );
        assert!(
            frozen
                .render(&mut renderer, &space, 1.0, (20, 0).into(), false)
                .is_some()
        );
        assert_eq!(
            frozen
                .render(&mut renderer, &space, 1.0, (0, 0).into(), true)
                .expect("redaction keeps the frozen pixels")
                .len(),
            1
        );
    }
}
