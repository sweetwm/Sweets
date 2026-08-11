use std::{error::Error, fmt};

use smithay::{
    backend::{
        allocator::{Buffer as AllocatorBuffer, Fourcc, dmabuf::Dmabuf},
        renderer::{
            Bind, ExportMem, Frame, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::utils::{Relocate, RelocateRenderElement},
            gles::{GlesMapping, GlesRenderer, GlesTexture},
            sync::SyncPoint,
        },
    },
    utils::{Buffer, Logical, Rectangle, Size, Transform},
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
    pub(crate) output_transform: Transform,
    pub(crate) clear_color: [f32; 4],
}

pub(crate) fn capture_display_frame(
    renderer: &mut GlesRenderer,
    source: &mut Dmabuf,
    source_sync: &SyncPoint,
    target: &CaptureTarget,
    buffer: &CaptureBuffer,
) -> Result<Option<CaptureOutcome>, CaptureRenderError> {
    let full_normal_shm = matches!(target.source, crate::capture::CaptureSource::Output)
        && target.transform == Transform::Normal
        && target.region_location == (0, 0).into()
        && (target.buffer_size.w, target.buffer_size.h) == (source.size().w, source.size().h)
        && !target.include_cursor
        && buffer.dmabuf().is_none();
    if !full_normal_shm {
        return Ok(None);
    }

    renderer
        .wait(source_sync)
        .context("waiting for the displayed capture frame")?;
    let source_size = source.size();
    let mut framebuffer = renderer
        .bind(source)
        .context("binding the displayed capture frame")?;
    let mapping = renderer
        .copy_framebuffer(
            &framebuffer,
            Rectangle::<i32, Buffer>::from_size(source_size),
            Fourcc::Xrgb8888,
        )
        .context("copying the displayed capture frame")?;
    let sync = renderer
        .render(&mut framebuffer, target.buffer_size, Transform::Normal)
        .context("starting displayed-frame readback fence")?
        .finish()
        .context("finishing displayed-frame readback fence")?;
    Ok(Some(CaptureOutcome::Captured {
        sync: Some(sync),
        readback: Some(mapping),
    }))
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
            transform: context.output_transform,
            clear_color: context.clear_color,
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
    let clear_color = target.clear_color(context.clear_color);
    match buffer.dmabuf() {
        Some(mut dmabuf) => {
            let mut framebuffer = renderer
                .bind(&mut dmabuf)
                .context("binding capture DMA-BUF")?;
            let result = tracker
                .render_output(renderer, &mut framebuffer, 0, &elements, clear_color)
                .context("rendering capture DMA-BUF")?;
            Ok(CaptureOutcome::Captured {
                sync: Some(result.sync),
                readback: None,
            })
        }
        None => {
            let buffer_size: Size<i32, Buffer> =
                (target.buffer_size.w, target.buffer_size.h).into();
            let mut texture =
                Offscreen::<GlesTexture>::create_buffer(renderer, target.fourcc(), buffer_size)
                    .context("allocating capture texture")?;
            let mut framebuffer = renderer
                .bind(&mut texture)
                .context("binding capture texture")?;
            tracker
                .render_output(renderer, &mut framebuffer, 0, &elements, clear_color)
                .context("rendering capture texture")?;
            let mapping = renderer
                .copy_framebuffer(
                    &framebuffer,
                    Rectangle::<i32, Buffer>::from_size(buffer_size),
                    target.fourcc(),
                )
                .context("copying capture texture")?;
            let sync = renderer
                .render(&mut framebuffer, target.buffer_size, Transform::Normal)
                .context("starting capture readback fence")?
                .finish()
                .context("finishing capture readback fence")?;
            Ok(CaptureOutcome::Captured {
                sync: Some(sync),
                readback: Some(mapping),
            })
        }
    }
}

pub(crate) fn finish_capture_readback(
    renderer: &mut GlesRenderer,
    target: &CaptureTarget,
    buffer: &CaptureBuffer,
    mapping: &GlesMapping,
) -> Result<(), CaptureRenderError> {
    let pixels = renderer
        .map_texture(mapping)
        .context("mapping capture texture")?;
    buffer
        .write_shm(target, pixels)
        .context("writing capture SHM buffer")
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
