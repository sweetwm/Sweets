use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            },
            gles::GlesRenderer,
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use super::super::upload::UploadLatch;
use crate::config::artwork::Artwork;

pub(super) struct ArtworkRenderer {
    artwork: Artwork,
    buffer: MemoryRenderBuffer,
    upload: UploadLatch,
}

impl ArtworkRenderer {
    pub(super) fn new(artwork: &Artwork) -> Self {
        Self {
            artwork: artwork.clone(),
            buffer: MemoryRenderBuffer::from_slice(
                &artwork.pixels,
                Fourcc::Abgr8888,
                artwork.size,
                1,
                Transform::Normal,
                None,
            ),
            upload: UploadLatch::default(),
        }
    }

    pub(super) fn matches(&self, artwork: &Artwork) -> bool {
        &self.artwork == artwork
    }

    pub(super) fn prepare(
        &self,
        renderer: &mut GlesRenderer,
        output_size: Size<i32, Logical>,
        scale: f64,
    ) -> Option<MemoryRenderBufferRenderElement<GlesRenderer>> {
        if self.artwork.opacity == 0 || output_size.w <= 0 || output_size.h <= 0 {
            return None;
        }
        let natural = Size::<f64, Logical>::from((
            f64::from(self.artwork.size.0),
            f64::from(self.artwork.size.1),
        ));
        let factor = (f64::from(self.artwork.width) / natural.w)
            .min(f64::from(output_size.w) / natural.w)
            .min(f64::from(output_size.h) / natural.h);
        let size = Size::<i32, Logical>::from((
            (natural.w * factor).round().max(1.0) as i32,
            (natural.h * factor).round().max(1.0) as i32,
        ));
        let location = Point::<f64, Logical>::from((
            f64::from(output_size.w - size.w) / 2.0,
            f64::from(output_size.h - size.h) / 2.0,
        ));
        let location: Point<i32, Physical> = location.to_physical_precise_round(scale);
        let element = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            location.to_f64(),
            &self.buffer,
            Some(f32::from(self.artwork.opacity) / 100.0),
            // Smithay otherwise uses the destination size as the source crop.
            Some(Rectangle::from_size(natural)),
            Some(size),
            Kind::Unspecified,
        );
        self.upload.background_artwork(element).ok()
    }
}
