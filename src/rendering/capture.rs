use std::{error::Error, fmt, rc::Rc};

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

use super::{
    CursorSnapshot, OutputSceneRenderer, RenderTarget, SceneOutput, SceneRenderElement,
    ViewImageCache,
};
use crate::{
    capture::{CaptureBuffer, CaptureOutcome, CaptureTarget},
    shell::{ProjectionRole, SceneElement},
};

pub(crate) struct CaptureRenderContext<'a> {
    pub(crate) scene_renderer: &'a OutputSceneRenderer,
    pub(crate) view_images: &'a ViewImageCache,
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
    let full_normal_shm =
        display_frame_reuse_eligible(target, source.size(), buffer.dmabuf().is_some());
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
        readback: Some(Rc::new(mapping)),
    }))
}

fn display_frame_reuse_eligible(
    target: &CaptureTarget,
    source_size: Size<i32, Buffer>,
    target_is_dmabuf: bool,
) -> bool {
    matches!(target.source, crate::capture::CaptureSource::Output { .. })
        && target.transform == Transform::Normal
        && target.region_location == (0, 0).into()
        && (target.buffer_size.w, target.buffer_size.h) == (source_size.w, source_size.h)
        && !target.include_cursor
        && !target_is_dmabuf
}

pub(crate) fn render_capture(
    renderer: &mut GlesRenderer,
    context: CaptureRenderContext<'_>,
    target: &CaptureTarget,
    buffer: &CaptureBuffer,
    damage_tracker: Option<&mut OutputDamageTracker>,
) -> Result<CaptureOutcome, CaptureRenderError> {
    let output = SceneOutput {
        geometry: context.output_geometry,
        name: &target.output_name,
        scale: target.scale(),
        transform: context.output_transform,
        clear_color: context.clear_color,
        target: if target.view_id().is_some() {
            RenderTarget::ViewCapture
        } else {
            RenderTarget::Capture {
                include_cursor: target.include_cursor,
            }
        },
        color: crate::color::description::ColorTarget::Sdr,
    };
    if target.view_id().is_none()
        && context
            .scene_renderer
            .capture_resize_pending(context.scene, output)
    {
        tracing::debug!(
            output = output.name,
            "deferred capture until the resize frame is ready"
        );
        return Ok(CaptureOutcome::Deferred);
    }
    let elements = context.scene_renderer.scene_elements(
        renderer,
        context.view_images,
        context.scene,
        context.cursor,
        output,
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
            let sync = super::render_with_blur_fallback(
                renderer,
                super::BlurPass::Capture,
                |renderer, _| {
                    tracker
                        .render_output(renderer, &mut framebuffer, 0, &elements, clear_color)
                        .map(|result| result.sync)
                },
            )
            .context("rendering capture DMA-BUF")?;
            Ok(CaptureOutcome::Captured {
                sync: Some(sync),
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
            super::render_with_blur_fallback(renderer, super::BlurPass::Capture, |renderer, _| {
                tracker
                    .render_output(renderer, &mut framebuffer, 0, &elements, clear_color)
                    .map(|_| ())
            })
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
                readback: Some(Rc::new(mapping)),
            })
        }
    }
}

impl OutputSceneRenderer {
    fn capture_resize_pending(&self, scene: &[SceneElement], output: SceneOutput<'_>) -> bool {
        scene.iter().any(|element| {
            if !element.visible_on_output(output.name, output.geometry) {
                return false;
            }
            match element {
                SceneElement::Resize(resize) => {
                    self.resize.borrow().capture_pending(resize, output)
                }
                SceneElement::Projected(run) => {
                    !matches!(run.role, ProjectionRole::Preview { blocked: true, .. })
                        && output.project(run).is_some_and(|(projected, _)| {
                            self.capture_resize_pending(&run.elements, projected)
                        })
                }
                _ => false,
            }
        })
    }
}

pub(crate) fn finish_capture_readback(
    renderer: &mut GlesRenderer,
    target: &CaptureTarget,
    buffer: &CaptureBuffer,
    mapping: &GlesMapping,
    range: std::ops::Range<usize>,
) -> Result<(), CaptureRenderError> {
    let pixels = renderer
        .map_texture(mapping)
        .context("mapping capture texture")?;
    buffer
        .write_shm(target, pixels, range)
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

#[cfg(test)]
mod tests {
    use smithay::{
        output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
        utils::{Buffer, Size, Transform},
    };

    use super::display_frame_reuse_eligible;
    use crate::capture::CaptureTarget;

    fn output() -> Output {
        let output = Output::new(
            "capture-reuse".to_owned(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Test".to_owned(),
                serial_number: "Test".to_owned(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (1920, 1080).into(),
                refresh: 60_000,
            }),
            Some(Transform::Normal),
            Some(Scale::Fractional(1.0)),
            Some((0, 0).into()),
        );
        output
    }

    #[test]
    fn displayed_frame_reuse_requires_exact_cursorless_shm_semantics() {
        let mut target = CaptureTarget::full(&output(), false).expect("test output has a mode");
        let source_size = Size::<i32, Buffer>::from((1920, 1080));
        assert!(display_frame_reuse_eligible(&target, source_size, false));

        target.include_cursor = true;
        assert!(!display_frame_reuse_eligible(&target, source_size, false));
        target.include_cursor = false;
        target.transform = Transform::_90;
        assert!(!display_frame_reuse_eligible(&target, source_size, false));
        target.transform = Transform::Normal;
        target.region_location = (1, 0).into();
        assert!(!display_frame_reuse_eligible(&target, source_size, false));
        target.region_location = (0, 0).into();
        assert!(!display_frame_reuse_eligible(&target, source_size, true));
        assert!(!display_frame_reuse_eligible(
            &target,
            Size::<i32, Buffer>::from((1919, 1080)),
            false,
        ));
    }

    #[test]
    fn cursor_free_reuse_respects_output_edges_and_hidden_state() {
        use smithay::input::pointer::{CursorIcon, CursorImageStatus};

        let mut cursor = super::CursorSnapshot {
            location: (2560.0, 0.0).into(),
            image: CursorImageStatus::Named(CursorIcon::Default),
            theme: crate::cursor::CursorThemeSnapshot::empty(),
            dnd_icon: None,
        };
        let left = smithay::utils::Rectangle::new((0, 0).into(), (2560, 1440).into());
        let right = smithay::utils::Rectangle::new((2560, 0).into(), (2560, 1440).into());
        assert!(cursor.is_absent_on(left));
        assert!(!cursor.is_absent_on(right));
        cursor.image = CursorImageStatus::Hidden;
        assert!(cursor.is_absent_on(right));
    }
}
