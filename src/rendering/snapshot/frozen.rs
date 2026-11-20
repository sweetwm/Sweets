use smithay::{
    backend::renderer::{
        element::{
            Element, Kind,
            texture::{TextureBuffer, TextureRenderElement},
            utils::RescaleRenderElement,
        },
        gles::{GlesRenderer, GlesTexture},
    },
    utils::{Physical, Point, Rectangle, Transform},
};

use super::{CachedBlur, CachedRenderElement, SnapshotOutputSpace, ViewImageCache, relocated};
use crate::{
    rendering::{
        SceneRenderElement,
        animation_snapshot::{SnapshotRenderError, render_snapshot_elements},
        upload::FillPixel,
    },
    shell::ImageId,
};

/// one immutable parent image with backdrops between its pixel planes
pub(in crate::rendering) struct FrozenLayerImage {
    planes: Vec<Plane>,
}

enum Plane {
    Pixels {
        buffer: TextureBuffer<GlesTexture>,
        bounds: Rectangle<i32, Physical>,
    },
    Backdrop(Box<CachedBlur>),
}

impl ViewImageCache {
    /// copies client pixels before a remap can replace their imported textures
    pub(in crate::rendering) fn freeze_layer(
        &self,
        renderer: &mut GlesRenderer,
        image: ImageId,
        target: &SnapshotOutputSpace,
        fill: &FillPixel,
    ) -> Result<FrozenLayerImage, SnapshotRenderError> {
        let (elements, separate_surfaces) = {
            let snapshots = self.snapshots.borrow();
            let snapshot = snapshots
                .get(&image)
                .filter(|image| image.has_content)
                .ok_or(SnapshotRenderError::EmptyContent)?;
            let held = snapshot.relocation_from(target);
            let elements = snapshot
                .elements
                .iter()
                .map(|element| relocated(element, held, target).into_owned())
                .collect::<Vec<_>>();
            (elements, snapshot.separate_surfaces)
        };
        let mut image = FrozenLayerImage { planes: Vec::new() };
        let mut pixels = Vec::new();
        for element in elements {
            match element {
                CachedRenderElement::Blur(effect) => {
                    image.flush(renderer, &mut pixels, target.scale())?;
                    image.planes.push(Plane::Backdrop(effect));
                }
                element => {
                    pixels.extend(element.render(renderer, target, fill, 1.0));
                    if separate_surfaces {
                        image.flush(renderer, &mut pixels, target.scale())?;
                    }
                }
            }
        }
        image.flush(renderer, &mut pixels, target.scale())?;
        if image
            .planes
            .iter()
            .all(|plane| matches!(plane, Plane::Backdrop(_)))
        {
            return Err(SnapshotRenderError::EmptyContent);
        }
        Ok(image)
    }
}

impl FrozenLayerImage {
    fn flush(
        &mut self,
        renderer: &mut GlesRenderer,
        pixels: &mut Vec<SceneRenderElement>,
        scale: f64,
    ) -> Result<(), SnapshotRenderError> {
        let Some(first) = pixels.first() else {
            return Ok(());
        };
        let bounds = pixels
            .iter()
            .skip(1)
            .fold(first.geometry(scale.into()), |bounds, element| {
                bounds.merge(element.geometry(scale.into()))
            });
        let (texture, _sync) = render_snapshot_elements(renderer, bounds, scale, pixels)?;
        self.planes.push(Plane::Pixels {
            buffer: TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None),
            bounds,
        });
        pixels.clear();
        Ok(())
    }

    /// replays the parent's planes with one physical translation and opacity
    pub(in crate::rendering) fn render(
        &self,
        renderer: &mut GlesRenderer,
        target: &SnapshotOutputSpace,
        fade: f32,
        offset: Point<i32, Physical>,
        capture: bool,
    ) -> Option<Vec<SceneRenderElement>> {
        self.planes.iter().try_fold(
            Vec::with_capacity(self.planes.len()),
            |mut elements, plane| {
                match plane {
                    Plane::Pixels { buffer, bounds } => {
                        elements.push(pixel_element(
                            buffer,
                            *bounds,
                            fade,
                            offset,
                            target.scale(),
                        )?);
                    }
                    Plane::Backdrop(effect) if !effect.excluded_from(capture) => {
                        let mut effect = effect.clone();
                        effect.translate(offset);
                        let element = effect.render(renderer, target, fade);
                        if element.is_none() && effect.visible_on(target) {
                            return None;
                        }
                        elements.extend(element);
                    }
                    Plane::Backdrop(_) => {}
                }
                Some(elements)
            },
        )
    }
}

fn pixel_element(
    buffer: &TextureBuffer<GlesTexture>,
    bounds: Rectangle<i32, Physical>,
    fade: f32,
    offset: Point<i32, Physical>,
    scale: f64,
) -> Option<SceneRenderElement> {
    let location = bounds.loc + offset;
    // Round the intermediate destination outward, then restore its exact pixel extent.
    let size = bounds.size.to_f64().to_logical(scale).to_i32_ceil();
    let texture = TextureRenderElement::from_texture_buffer(
        location.to_f64(),
        buffer,
        Some(fade),
        Some(Rectangle::from_size(bounds.size.to_f64().to_logical(1.0))),
        Some(size),
        Kind::Unspecified,
    );
    let mapped = texture.geometry(scale.into()).size;
    if mapped.w <= 0 || mapped.h <= 0 {
        return None;
    }
    Some(
        RescaleRenderElement::from_element(
            texture,
            location,
            (
                f64::from(bounds.size.w) / f64::from(mapped.w),
                f64::from(bounds.size.h) / f64::from(mapped.h),
            ),
        )
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{desktop::ViewId, rendering::snapshot::CachedSnapshot};
    use smithay::backend::{
        allocator::Fourcc,
        renderer::{ExportMem, ImportMem, Texture},
    };

    #[test]
    fn a_frozen_layer_keeps_pixels_when_the_imported_texture_is_reused() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; frozen layer lab skipped");
            return;
        };
        for (scale, logical) in [
            (0.5, 2),
            (0.1, 20),
            (0.75, 2),
            (1.0, 3),
            (1.25, 2),
            (1.5, 2),
            (2.0, 2),
            (16.0, 2),
        ] {
            let red = [255, 0, 0, 255].repeat(9);
            let black = [0, 0, 0, 255].repeat(9);
            let texture = renderer
                .import_memory(&red, Fourcc::Abgr8888, (3, 3).into(), false)
                .expect("source upload");
            let physical = (f64::from(logical) * scale).round() as i32;
            let bounds = Rectangle::new((2, 3).into(), (physical, physical).into());
            let space =
                SnapshotOutputSpace::new("test", Rectangle::from_size((100, 100).into()), scale);
            let image = ImageId::View(ViewId::for_test(1));
            let cache = ViewImageCache::new(false);
            cache.snapshots.borrow_mut().insert(
                image,
                CachedSnapshot {
                    elements: vec![CachedRenderElement::Texture {
                        client_buffer: None,
                        buffer: TextureBuffer::from_texture(
                            &renderer,
                            texture.clone(),
                            1,
                            Transform::Normal,
                            None,
                        ),
                        location: bounds.loc.to_f64(),
                        alpha: 1.0,
                        src: Rectangle::from_size((3.0, 3.0).into()),
                        size: (logical, logical).into(),
                        clip: bounds,
                        rounding: None,
                    }],
                    space: Some(space.clone()),
                    has_content: true,
                    ..Default::default()
                },
            );
            let frozen = cache
                .freeze_layer(&mut renderer, image, &space, &FillPixel::new())
                .expect("source freeze");
            renderer
                .update_memory(&texture, &black, Rectangle::from_size(texture.size()))
                .expect("client texture reuse");
            for (pixels, offset) in [(&black, (0, 0)), (&red, (1, 2))] {
                let elements = if offset == (0, 0) {
                    cache
                        .render(&mut renderer, image, 1.0, &space, &FillPixel::new(), false)
                        .expect("updated live image")
                } else {
                    frozen
                        .render(&mut renderer, &space, 1.0, offset.into(), false)
                        .expect("frozen image")
                };
                let mut target = bounds;
                target.loc += Point::from(offset);
                assert_eq!(elements[0].geometry(scale.into()), target);
                let (copy, sync) =
                    render_snapshot_elements(&mut renderer, target, scale, &elements)
                        .expect("readback draw");
                sync.wait().expect("readback ready");
                let mapping = renderer
                    .copy_texture(&copy, Rectangle::from_size(copy.size()), Fourcc::Abgr8888)
                    .expect("readback copy");
                assert_eq!(
                    renderer.map_texture(&mapping).expect("readback map"),
                    [pixels[0], pixels[1], pixels[2], pixels[3]]
                        .repeat((physical * physical) as usize)
                        .as_slice()
                );
            }
        }
    }
}
