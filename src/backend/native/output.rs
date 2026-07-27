use smithay::{
    backend::{
        allocator::{
            Fourcc,
            gbm::{GbmAllocator, GbmBufferFlags},
        },
        drm::{
            DrmDevice, DrmDeviceFd,
            compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
        },
        renderer::gles::GlesRenderer,
    },
    desktop::utils::OutputPresentationFeedback,
    output::{Mode as OutputMode, Output, OutputModeSource, PhysicalProperties, Scale, Subpixel},
    reexports::drm::control::{Mode, connector, crtc},
    utils::{Logical, Size},
};

use super::{error::ScanoutError, frame_security::PendingPageFlip, gpu::NativeGpu};
use crate::{
    capture::{CaptureBuffer, CaptureOutcome, CaptureTarget},
    rendering::{
        CaptureRenderContext, CaptureRenderError, CursorRenderer, CursorSnapshot, RenderTarget,
        SceneOutput, output_geometry, render_capture, take_presentation_feedback,
    },
    shell::SceneElement,
};

type ScanoutCompositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    OutputPresentationFeedback,
    DrmDeviceFd,
>;
pub(super) struct ConnectorCandidate {
    pub(super) handle: connector::Handle,
    pub(super) name: String,
    pub(super) physical_size_mm: Option<(u32, u32)>,
    pub(super) subpixel: Subpixel,
    pub(super) modes: Vec<Mode>,
    pub(super) compatible_crtcs: Vec<crtc::Handle>,
}

pub(super) struct InitialOutputState {
    pub(super) output: Option<Output>,
    pub(super) powered: bool,
}

pub(crate) struct FrameCompletion {
    pub(crate) submitted: bool,
    pub(crate) secure: bool,
    pub(crate) redraw_pending: bool,
    pub(crate) presentation_feedback: Option<OutputPresentationFeedback>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RenderOutcome {
    Queued,
    Deferred,
    NoDamage,
    PoweredOff,
}

pub(super) struct NativeOutput {
    name: String,
    connector: connector::Handle,
    mode: Mode,
    crtc: crtc::Handle,
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    logical_size: Size<i32, Logical>,
    output: Output,
    cursor_renderer: CursorRenderer,
    compositor: ScanoutCompositor,
    clear_color: [f32; 4],
    page_flip: PendingPageFlip,
    redraw_pending: bool,
    powered: bool,
}

impl NativeOutput {
    pub(super) fn new(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        scanout: (crtc::Handle, Mode),
        desired: &crate::backend::output_config::DesiredOutputState,
        initial: InitialOutputState,
        clear_color: [f32; 4],
    ) -> Result<Self, ScanoutError> {
        let (crtc, mode) = scanout;
        let scale = desired.scale;
        let transform = desired.transform;
        let surface = device
            .create_surface(crtc, mode, &[candidate.handle])
            .map_err(ScanoutError::CreateSurface)?;
        let gbm = gpu.gbm();
        let renderer_formats = gpu.formats();
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
        );
        let exporter = GbmFramebufferExporter::new(gbm.clone(), None.into());
        let output = initial.output.unwrap_or_else(|| create_output(&candidate));
        let output_mode = OutputMode::from(mode);
        let output_scale = Scale::Fractional(scale.as_f64());
        let output_transform = crate::backend::output_config::smithay_transform(transform);
        if output.current_mode() != Some(output_mode)
            || output.current_transform() != output_transform
            || output.current_scale().fractional_scale() != scale.as_f64()
        {
            output.change_current_state(
                Some(output_mode),
                Some(output_transform),
                Some(output_scale),
                None,
            );
        }
        output.set_preferred(output_mode);
        let compositor = DrmCompositor::new(
            OutputModeSource::Auto(output.downgrade()),
            surface,
            None,
            allocator,
            exporter,
            [Fourcc::Xrgb8888, Fourcc::Argb8888],
            renderer_formats,
            device.cursor_size(),
            Some(gbm),
        )
        .map_err(|source| ScanoutError::Compositor(Box::new(source)))?;

        let mut output = Self {
            name: candidate.name,
            connector: candidate.handle,
            mode,
            crtc,
            scale,
            transform,
            logical_size: desired.logical_size().into(),
            output,
            cursor_renderer: CursorRenderer::new(),
            compositor,
            clear_color,
            page_flip: PendingPageFlip::default(),
            redraw_pending: false,
            powered: initial.powered,
        };
        if initial.powered {
            let cursor = CursorSnapshot {
                location: (0.0, 0.0).into(),
                image: smithay::input::pointer::CursorImageStatus::Hidden,
            };
            let _ = output.render(gpu.renderer(), &[], &cursor, false)?;
        } else {
            output.compositor.clear().map_err(ScanoutError::Power)?;
        }
        Ok(output)
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn crtc(&self) -> crtc::Handle {
        self.crtc
    }

    pub(super) fn matches_scanout(&self, candidate: &ConnectorCandidate, mode: Mode) -> bool {
        self.connector == candidate.handle
            && self.mode == mode
            && candidate.compatible_crtcs.contains(&self.crtc)
    }

    pub(super) fn output(&self) -> &Output {
        &self.output
    }

    pub(super) fn logical_size(&self) -> Size<i32, Logical> {
        self.logical_size
    }

    pub(super) fn is_powered(&self) -> bool {
        self.powered
    }

    pub(super) fn apply_output_state(
        &mut self,
        desired: &crate::backend::output_config::DesiredOutputState,
    ) -> bool {
        if self.scale == desired.scale && self.transform == desired.transform {
            return false;
        }
        self.scale = desired.scale;
        self.transform = desired.transform;
        self.logical_size = desired.logical_size().into();
        self.output.change_current_state(
            None,
            Some(desired.smithay_transform()),
            Some(desired.smithay_scale()),
            None,
        );
        self.redraw_pending = true;
        self.compositor.reset_buffer_ages();
        true
    }

    pub(super) fn set_position(&self, position: (i32, i32)) {
        self.output
            .change_current_state(None, None, None, Some(position.into()));
    }

    pub(super) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
    }

    pub(super) fn pause(&mut self) {
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        self.compositor.reset_buffer_ages();
    }

    pub(super) fn resume(&mut self) -> Result<(), ScanoutError> {
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        self.compositor.reset_state().map_err(ScanoutError::Reset)?;
        self.compositor.reset_buffers();
        if !self.powered {
            self.compositor.clear().map_err(ScanoutError::Power)?;
        }
        Ok(())
    }

    pub(super) fn set_powered(
        &mut self,
        powered: bool,
        session_active: bool,
    ) -> Result<bool, ScanoutError> {
        if self.powered == powered {
            return Ok(false);
        }
        if !powered && session_active {
            self.compositor.clear().map_err(ScanoutError::Power)?;
        }
        self.powered = powered;
        self.page_flip.clear();
        self.redraw_pending = powered;
        self.compositor.reset_buffer_ages();
        Ok(true)
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        secure_scene: bool,
    ) -> Result<RenderOutcome, ScanoutError> {
        if !self.powered {
            return Ok(RenderOutcome::PoweredOff);
        }
        if self.page_flip.is_pending() {
            self.redraw_pending = true;
            return Ok(RenderOutcome::Deferred);
        }

        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let output_name = self.output.name();
        let elements = self.cursor_renderer.scene_elements(
            renderer,
            surfaces,
            cursor,
            SceneOutput {
                geometry,
                name: &output_name,
                scale: self.scale.as_f64(),
                target: RenderTarget::Display,
            },
        );
        let frame = self
            .compositor
            .render_frame(renderer, &elements, self.clear_color, FrameFlags::empty())
            .map_err(|source| ScanoutError::Render(Box::new(source)))?;
        self.redraw_pending = false;
        if frame.is_empty {
            return Ok(RenderOutcome::NoDamage);
        }
        if frame.needs_sync()
            && let PrimaryPlaneElement::Swapchain(primary) = &frame.primary_element
        {
            primary
                .sync
                .wait()
                .map_err(|source| ScanoutError::Sync(Box::new(source)))?;
        }
        drop(frame);

        let feedback = take_presentation_feedback(&self.output, surfaces, cursor, geometry);
        self.compositor
            .queue_frame(feedback)
            .map_err(|source| ScanoutError::Queue(Box::new(source)))?;
        self.page_flip.queue(secure_scene);
        Ok(RenderOutcome::Queued)
    }

    pub(super) fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut smithay::backend::renderer::damage::OutputDamageTracker>,
    ) -> Result<CaptureOutcome, CaptureRenderError> {
        let geometry = output_geometry(self.output.current_location(), self.logical_size);
        render_capture(
            renderer,
            CaptureRenderContext {
                cursor_renderer: &self.cursor_renderer,
                scene: surfaces,
                cursor,
                output_geometry: geometry,
                clear_color: self.clear_color,
            },
            target,
            buffer,
            damage_tracker,
        )
    }

    pub(super) fn complete_page_flip(&mut self) -> Result<FrameCompletion, ScanoutError> {
        if !self.page_flip.is_pending() {
            return Ok(FrameCompletion {
                submitted: false,
                secure: false,
                redraw_pending: false,
                presentation_feedback: None,
            });
        }
        let presentation_feedback = self
            .compositor
            .frame_submitted()
            .map_err(|source| ScanoutError::FrameSubmitted(Box::new(source)))?;
        let submitted = presentation_feedback.is_some();
        let secure = self.page_flip.complete(submitted);
        Ok(FrameCompletion {
            submitted,
            secure,
            redraw_pending: std::mem::take(&mut self.redraw_pending),
            presentation_feedback,
        })
    }
}

fn create_output(candidate: &ConnectorCandidate) -> Output {
    let (width, height) = candidate.physical_size_mm.unwrap_or((0, 0));
    Output::new(
        candidate.name.clone(),
        PhysicalProperties {
            size: (width as i32, height as i32).into(),
            subpixel: candidate.subpixel,
            make: "Unknown".to_owned(),
            model: candidate.name.clone(),
            serial_number: "Unknown".to_owned(),
        },
    )
}
