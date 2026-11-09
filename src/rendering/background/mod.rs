mod artwork;
mod program;
#[cfg(test)]
mod tests;

use smithay::{
    backend::renderer::{
        ContextId, Renderer,
        element::memory::MemoryRenderBufferRenderElement,
        element::{Kind, render_elements},
        gles::{GlesRenderer, GlesTexture, element::PixelShaderElement},
    },
    utils::{Logical, Rectangle, Size},
};
use sweets_config::Background;

render_elements! {
    pub(crate) BackdropElement<=GlesRenderer>;
    Surface=super::color::ColorSurfaceElement,
    Background=PixelShaderElement,
    Artwork=MemoryRenderBufferRenderElement<GlesRenderer>,
}

#[derive(Default)]
pub(super) struct BackgroundRenderer {
    paint: Background,
    cached: Option<CachedElement>,
    artwork: Option<artwork::ArtworkRenderer>,
}

struct CachedElement {
    context: ContextId<GlesTexture>,
    size: Size<i32, Logical>,
    scale: f64,
    element: PixelShaderElement,
}

impl BackgroundRenderer {
    pub(super) fn replace_artwork(
        &mut self,
        artwork: Option<&crate::config::artwork::Artwork>,
    ) -> bool {
        if match (&self.artwork, artwork) {
            (Some(current), Some(next)) => current.matches(next),
            (None, None) => true,
            _ => false,
        } {
            return false;
        }
        self.artwork = artwork.map(artwork::ArtworkRenderer::new);
        true
    }

    pub(super) fn prepare_artwork(
        &self,
        renderer: &mut GlesRenderer,
        size: Size<i32, Logical>,
        scale: f64,
    ) -> Option<MemoryRenderBufferRenderElement<GlesRenderer>> {
        self.artwork.as_ref()?.prepare(renderer, size, scale)
    }

    pub(super) fn replace(&mut self, paint: &Background) -> bool {
        if self.paint == *paint {
            return false;
        }
        self.paint = paint.clone();
        self.cached = None;
        true
    }

    pub(super) fn clear_color(&self) -> [f32; 4] {
        self.paint.clear_color().as_f32()
    }

    pub(super) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size<i32, Logical>,
        scale: f64,
    ) -> Option<PixelShaderElement> {
        if self.paint.is_solid() || size.w <= 0 || size.h <= 0 {
            return None;
        }
        let context = renderer.context_id();
        if let Some(cached) = &self.cached
            && cached.context == context
            && cached.size == size
            && cached.scale == scale
        {
            return Some(cached.element.clone());
        }
        let shader = program::get(renderer)?;
        let area = Rectangle::from_size(size);
        let element = PixelShaderElement::new(
            shader,
            area,
            Some(vec![area]),
            1.0,
            program::uniforms(&self.paint, size, scale),
            Kind::Unspecified,
        );
        self.cached = Some(CachedElement {
            context,
            size,
            scale,
            element: element.clone(),
        });
        Some(element)
    }
}
