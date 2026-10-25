use std::collections::HashMap;

use smithay::{
    backend::renderer::{
        ContextId, Texture,
        element::{
            Id, Kind,
            texture::{TextureRenderBuffer, TextureRenderElement},
            utils::CropRenderElement,
        },
        gles::{GlesRenderer, GlesTexture},
        utils::CommitCounter,
    },
    utils::{Rectangle, Transform},
};

use super::{
    OutputSceneRenderer, RenderTarget, SceneOutput, SceneRenderElement,
    blur::PreparedOptimizedBlur,
    rounding::{RoundedTextureRenderElement, TextureRoundingMapping, fitted_radius, shaders},
};
use crate::shell::{SceneBorder, SceneElement};

#[derive(Default)]
pub(super) struct WallpaperCache(HashMap<Id, Entry>);

struct Entry {
    context: ContextId<GlesTexture>,
    version: (usize, CommitCounter),
    buffer: TextureRenderBuffer<GlesTexture>,
}

impl WallpaperCache {
    pub(super) fn release(&mut self) {
        self.0.clear();
    }
    pub(super) fn retain(&mut self, scene: &[SceneElement]) {
        self.0.retain(|id, _| {
            scene
                .iter()
                .any(|element| matches!(element, SceneElement::Wallpaper(fill) if fill.id == *id))
        });
    }
}

impl OutputSceneRenderer {
    pub(super) fn wallpaper_element(
        &self,
        renderer: &mut GlesRenderer,
        fill: &SceneBorder,
        source: &PreparedOptimizedBlur,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let program = shaders(renderer).0?;
        let shape = Rectangle::new(
            (fill.shape.loc - output.geometry.loc).to_f64(),
            fill.shape.size.to_f64(),
        );
        let location: smithay::utils::Point<i32, smithay::utils::Physical> =
            shape.loc.to_physical_precise_round(output.scale);
        let location = location.to_f64();
        let size = source.texture.size().to_logical(1, Transform::Normal);
        let source_rect = Rectangle::from_size(size.to_f64());
        let element = if output.target == RenderTarget::Display {
            let mut cache = self.wallpaper.borrow_mut();
            let version = (source.generation, fill.commit);
            let entry = cache.0.entry(fill.id.clone()).or_insert_with(|| Entry {
                context: source.context.clone(),
                version,
                buffer: TextureRenderBuffer::from_texture(
                    renderer,
                    source.texture.clone(),
                    1,
                    Transform::Normal,
                    None,
                ),
            });
            if entry.context != source.context {
                entry.context = source.context.clone();
                entry.buffer = TextureRenderBuffer::from_texture(
                    renderer,
                    source.texture.clone(),
                    1,
                    Transform::Normal,
                    None,
                );
                entry.version = version;
            } else if entry.version != version {
                entry.buffer.update_from_texture(
                    renderer,
                    source.texture.clone(),
                    1,
                    Transform::Normal,
                    None,
                );
                entry.version = version;
            }
            TextureRenderElement::from_texture_render_buffer(
                location,
                &entry.buffer,
                Some(fill.fill.stops()[0][3]),
                Some(source_rect),
                Some(fill.shape.size),
                Kind::Unspecified,
            )
        } else {
            let cache = self.wallpaper.borrow();
            let entry = cache.0.get(&fill.id)?;
            if entry.context != source.context || entry.version.0 != source.generation {
                return None;
            }
            TextureRenderElement::from_texture_render_buffer(
                location,
                &entry.buffer,
                Some(fill.fill.stops()[0][3]),
                Some(source_rect),
                Some(fill.shape.size),
                Kind::Unspecified,
            )
        };
        let mapping = TextureRoundingMapping {
            buffer_size: size,
            view_src: Rectangle::from_size(size.to_f64()),
            transform: Transform::Normal,
            y_inverted: source.texture.is_y_inverted(),
        };
        let rounded = RoundedTextureRenderElement::from_snapshot(
            element,
            output.scale,
            shape,
            fitted_radius(fill.content_radius, shape.size),
            mapping,
            program,
        );
        let crop =
            super::physical_rect_from_rounded_edges(fill.geometry, output.geometry, output.scale);
        CropRenderElement::from_element(rounded, output.scale, crop).map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{BorderFill, SceneFillKind};
    use smithay::{
        backend::renderer::{Color32F, damage::OutputDamageTracker},
        utils::Scale,
    };

    #[test]
    fn wallpaper_stream_damage_tracks_source_and_chrome_but_stays_idle_between_changes() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            return;
        };
        let scene = OutputSceneRenderer::new();
        let geometry = Rectangle::new((16, 16).into(), (64, 48).into());
        let mut fill = SceneBorder {
            id: Id::new(),
            commit: Default::default(),
            kind: SceneFillKind::Whole,
            fill: BorderFill::solid(Color32F::BLACK),
            geometry,
            shape: geometry,
            content: geometry,
            content_radius: sweets_config::CornerRadius::uniform(8),
            outer_radius: None,
            width: 0,
            primary: true,
            output_name: "test".to_owned(),
            exclusive_output: true,
            snapshot_owner: None,
            special: false,
            clip: None,
        };
        let display = SceneOutput {
            geometry: Rectangle::from_size((128, 96).into()),
            name: "test",
            scale: 1.0,
            transform: Transform::Normal,
            clear_color: [1.0, 0.0, 0.0, 1.0],
            target: RenderTarget::Display,
            color: crate::color::description::ColorTarget::Sdr,
        };
        let capture = SceneOutput {
            target: RenderTarget::Capture {
                include_cursor: false,
            },
            ..display
        };
        let source = scene
            .optimized_blur
            .borrow_mut()
            .prepare(
                &mut renderer,
                "test",
                (128, 96).into(),
                1.0,
                Transform::Normal,
                display.clear_color,
                None,
                &[],
            )
            .expect("source")
            .source;
        assert!(
            scene
                .wallpaper_element(&mut renderer, &fill, &source, display)
                .is_some()
        );
        let mut tracker = OutputDamageTracker::new((128, 96), Scale::from(1.0), Transform::Normal);
        let element = scene
            .wallpaper_element(&mut renderer, &fill, &source, capture)
            .expect("capture");
        assert!(
            tracker
                .damage_output(1, &[element])
                .expect("damage")
                .0
                .is_some()
        );
        let element = scene
            .wallpaper_element(&mut renderer, &fill, &source, capture)
            .expect("unchanged capture");
        assert!(
            tracker
                .damage_output(1, &[element])
                .expect("damage")
                .0
                .is_none()
        );
        let source = scene
            .optimized_blur
            .borrow_mut()
            .prepare(
                &mut renderer,
                "test",
                (128, 96).into(),
                1.0,
                Transform::Normal,
                [0.0, 1.0, 0.0, 1.0],
                None,
                &[],
            )
            .expect("changed source")
            .source;
        assert!(
            scene
                .wallpaper_element(&mut renderer, &fill, &source, display)
                .is_some()
        );
        let element = scene
            .wallpaper_element(&mut renderer, &fill, &source, capture)
            .expect("updated capture");
        assert!(
            tracker
                .damage_output(1, &[element])
                .expect("damage")
                .0
                .is_some(),
            "a source-only change must wake a damage-aware stream"
        );
        fill.content_radius = sweets_config::CornerRadius::uniform(16);
        fill.commit.increment();
        assert!(
            scene
                .wallpaper_element(&mut renderer, &fill, &source, display)
                .is_some()
        );
        let element = scene
            .wallpaper_element(&mut renderer, &fill, &source, capture)
            .expect("restyled capture");
        assert!(
            tracker
                .damage_output(1, &[element])
                .expect("damage")
                .0
                .is_some()
        );
        let element = scene
            .wallpaper_element(&mut renderer, &fill, &source, capture)
            .expect("idle capture");
        assert!(
            tracker
                .damage_output(1, &[element])
                .expect("damage")
                .0
                .is_none()
        );
    }
}
