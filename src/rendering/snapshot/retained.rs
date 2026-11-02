use std::collections::HashSet;

use smithay::{
    backend::renderer::{
        Texture,
        element::{Element, texture::TextureBuffer},
        gles::GlesRenderer,
    },
    utils::{Rectangle, Transform},
};

use super::{CachedContentImage, CachedRenderElement, ViewImageCache};
use crate::{
    rendering::{
        animation_snapshot::{AnimationSnapshotCache, AnimationSnapshotError},
        rounding::TextureRoundingMapping,
    },
    shell::{ImageId, SceneElement, SceneViewImage},
};

impl ViewImageCache {
    /// retention must preserve pixels without holding a client's next free buffer
    pub(in crate::rendering) fn freeze_retained(
        &self,
        renderer: &mut GlesRenderer,
        copies: &mut AnimationSnapshotCache,
        scene: &[SceneElement],
    ) {
        copies.maintain();
        let images = scene
            .iter()
            .flat_map(|element| match element {
                SceneElement::Projected(run) => run.elements.as_slice(),
                element => std::slice::from_ref(element),
            })
            .filter_map(|element| match element {
                SceneElement::Surface(surface) => match surface.image {
                    SceneViewImage::Retain(image) => Some(image),
                    _ => None,
                },
                SceneElement::CloseFade(close) => Some(close.image),
                _ => None,
            })
            .collect::<HashSet<_>>();
        for image in images {
            if let Err(error) = self.freeze_image(renderer, copies, image) {
                self.snapshots.borrow_mut().remove(&image);
                tracing::warn!(?image, %error, "discarded a retained image whose copy failed");
            }
        }
    }

    fn freeze_image(
        &self,
        renderer: &mut GlesRenderer,
        copies: &mut AnimationSnapshotCache,
        image: ImageId,
    ) -> Result<(), AnimationSnapshotError> {
        let Some((mut elements, scale)) =
            self.snapshots.borrow().get(&image).and_then(|snapshot| {
                if !snapshot.elements.iter().any(|element| {
                    matches!(
                        element,
                        CachedRenderElement::Texture {
                            client_buffer: Some(_),
                            ..
                        }
                    )
                }) {
                    return None;
                }
                snapshot
                    .space
                    .as_ref()
                    .map(|space| (snapshot.elements.clone(), space.scale()))
            })
        else {
            return Ok(());
        };
        let mut changed = false;
        for element in &mut elements {
            changed |= element.freeze_client(renderer, copies, scale)?;
        }
        if changed && let Some(snapshot) = self.snapshots.borrow_mut().get_mut(&image) {
            snapshot.elements = elements;
        }
        Ok(())
    }
}

impl CachedRenderElement {
    fn freeze_client(
        &mut self,
        renderer: &mut GlesRenderer,
        copies: &mut AnimationSnapshotCache,
        scale: f64,
    ) -> Result<bool, AnimationSnapshotError> {
        let Self::Texture {
            client_buffer: Some(client),
            ..
        } = self
        else {
            return Ok(false);
        };
        let client = client.clone();
        let Some(element) = self.render_source_content(scale) else {
            return Ok(false);
        };
        let bounds = element.geometry(scale.into());
        let texture = copies.copy_retained_plane(
            renderer,
            CachedContentImage {
                buffers: vec![client],
                elements: vec![element],
                content: Some(bounds),
            },
            bounds,
            scale,
        )?;
        let texture_size = texture.size();
        let source = Rectangle::from_size(texture_size.to_f64().to_logical(1.0, Transform::Normal));
        if let Self::Texture {
            buffer,
            src,
            rounding,
            client_buffer,
            ..
        } = self
        {
            *buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
            *src = source;
            *client_buffer = None;
            if let Some((_, _, mapping)) = rounding {
                *mapping = TextureRoundingMapping {
                    buffer_size: texture_size.to_logical(1, Transform::Normal),
                    view_src: source,
                    transform: Transform::Normal,
                    y_inverted: false,
                };
            }
        }
        Ok(true)
    }
}
