use std::{error::Error, fmt};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            element::utils::{Relocate, RelocateRenderElement},
            gles::{GlesRenderer, GlesTexture},
        },
    },
    utils::{Buffer, Logical, Rectangle, Size},
};

use super::{CursorRenderer, CursorSnapshot, RenderTarget, SceneOutput, SceneRenderElement};
use crate::{
    capture::{CaptureBuffer, CaptureOutcome, CaptureTarget},
    shell::SceneElement,
};

pub(crate) struct CaptureRenderContext<'a> {
    pub(crate) cursor_renderer: &'a CursorRenderer,
    pub(crate) scene: &'a [SceneElement],
    pub(crate) cursor: &'a CursorSnapshot,
    pub(crate) output_geometry: Rectangle<i32, Logical>,
    pub(crate) clear_color: [f32; 4],
}

pub(crate) fn render_capture(
    renderer: &mut GlesRenderer,
    context: CaptureRenderContext<'_>,
    target: &CaptureTarget,
    buffer: &CaptureBuffer,
    damage_tracker: Option<&mut OutputDamageTracker>,
) -> Result<CaptureOutcome, CaptureRenderError> {
    let elements = context.cursor_renderer.scene_elements(
        renderer,
        context.scene,
        context.cursor,
        SceneOutput {
            geometry: context.output_geometry,
            name: &target.output_name,
            scale: target.scale(),
            target: RenderTarget::Capture {
                include_cursor: target.include_cursor,
            },
        },
    );
    let offset = target.region_location.upscale(-1);
    let elements = elements
        .into_iter()
        .map(|element| RelocateRenderElement::from_element(element, offset, Relocate::Relative))
        .collect::<Vec<RelocateRenderElement<SceneRenderElement>>>();

    if let Some(tracker) = damage_tracker {
        let (damage, _) = tracker
            .damage_output(1, &elements)
            .context("calculating capture damage")?;
        if damage.is_none() {
            return Ok(CaptureOutcome::NoDamage);
        }
    }

    let mut tracker =
        OutputDamageTracker::new(target.buffer_size, target.scale(), target.transform);
    match buffer.dmabuf() {
        Some(mut dmabuf) => {
            let mut framebuffer = renderer
                .bind(&mut dmabuf)
                .context("binding capture DMA-BUF")?;
            let result = tracker
                .render_output(
                    renderer,
                    &mut framebuffer,
                    0,
                    &elements,
                    context.clear_color,
                )
                .context("rendering capture DMA-BUF")?;
            Ok(CaptureOutcome::Captured {
                sync: Some(result.sync),
            })
        }
        None => {
            let buffer_size: Size<i32, Buffer> =
                (target.buffer_size.w, target.buffer_size.h).into();
            let mut texture =
                Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Xrgb8888, buffer_size)
                    .context("allocating capture texture")?;
            let mut framebuffer = renderer
                .bind(&mut texture)
                .context("binding capture texture")?;
            tracker
                .render_output(
                    renderer,
                    &mut framebuffer,
                    0,
                    &elements,
                    context.clear_color,
                )
                .context("rendering capture texture")?;
            let mapping = renderer
                .copy_framebuffer(
                    &framebuffer,
                    Rectangle::<i32, Buffer>::from_size(buffer_size),
                    Fourcc::Xrgb8888,
                )
                .context("copying capture texture")?;
            let pixels = renderer
                .map_texture(&mapping)
                .context("mapping capture texture")?;
            buffer
                .write_shm(target.buffer_size, pixels)
                .context("writing capture SHM buffer")?;
            Ok(CaptureOutcome::Captured { sync: None })
        }
    }
}

#[derive(Debug)]
pub(crate) struct CaptureRenderError {
    operation: &'static str,
    source: Box<dyn Error>,
}

impl fmt::Display for CaptureRenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.operation, self.source)
    }
}

impl Error for CaptureRenderError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.source.as_ref())
    }
}

trait ResultContext<T> {
    fn context(self, operation: &'static str) -> Result<T, CaptureRenderError>;
}

impl<T, E> ResultContext<T> for Result<T, E>
where
    E: Error + 'static,
{
    fn context(self, operation: &'static str) -> Result<T, CaptureRenderError> {
        self.map_err(|source| CaptureRenderError {
            operation,
            source: Box::new(source),
        })
    }
}
