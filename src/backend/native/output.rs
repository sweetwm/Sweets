use std::{error::Error, fmt};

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
    utils::{Logical, Size, Transform},
};

use super::gpu::NativeGpu;
use crate::{
    rendering::{CursorRenderer, CursorSnapshot, output_geometry, take_presentation_feedback},
    shell::SceneElement,
};

type ScanoutCompositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    OutputPresentationFeedback,
    DrmDeviceFd,
>;
type BoxedError = Box<dyn Error + Send + Sync>;

pub(super) struct ConnectorCandidate {
    pub(super) handle: connector::Handle,
    pub(super) name: String,
    pub(super) physical_size_mm: Option<(u32, u32)>,
    pub(super) subpixel: Subpixel,
    pub(super) modes: Vec<Mode>,
    pub(super) compatible_crtcs: Vec<crtc::Handle>,
}

pub(crate) struct FrameCompletion {
    pub(crate) submitted: bool,
    pub(crate) redraw_pending: bool,
    pub(crate) presentation_feedback: Option<OutputPresentationFeedback>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RenderOutcome {
    Queued,
    Deferred,
    NoDamage,
}

pub(super) struct NativeOutput {
    name: String,
    connector: connector::Handle,
    mode: Mode,
    crtc: crtc::Handle,
    output: Output,
    cursor_renderer: CursorRenderer,
    compositor: ScanoutCompositor,
    clear_color: [f32; 4],
    page_flip_pending: bool,
    redraw_pending: bool,
}

impl NativeOutput {
    pub(super) fn new(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        crtc: crtc::Handle,
        mode: Mode,
        existing_output: Option<Output>,
        clear_color: [f32; 4],
    ) -> Result<Self, ScanoutError> {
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
        let output = existing_output.unwrap_or_else(|| create_output(&candidate));
        let output_mode = OutputMode::from(mode);
        if output.current_mode() != Some(output_mode)
            || output.current_transform() != Transform::Normal
            || !matches!(output.current_scale(), Scale::Integer(1))
        {
            output.change_current_state(
                Some(output_mode),
                Some(Transform::Normal),
                Some(Scale::Integer(1)),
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
            output,
            cursor_renderer: CursorRenderer::new(),
            compositor,
            clear_color,
            page_flip_pending: false,
            redraw_pending: false,
        };
        let cursor = CursorSnapshot {
            location: (0.0, 0.0).into(),
            image: smithay::input::pointer::CursorImageStatus::Hidden,
        };
        let _ = output.render(gpu.renderer(), &[], &cursor)?;
        Ok(output)
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn crtc(&self) -> crtc::Handle {
        self.crtc
    }

    pub(super) fn matches(&self, candidate: &ConnectorCandidate, mode: Mode) -> bool {
        self.connector == candidate.handle
            && self.mode == mode
            && candidate.compatible_crtcs.contains(&self.crtc)
    }

    pub(super) fn output(&self) -> &Output {
        &self.output
    }

    pub(super) fn logical_size(&self) -> Size<i32, Logical> {
        self.output
            .current_mode()
            .map(|mode| mode.size)
            .unwrap_or_default()
            .to_logical(1)
    }

    pub(super) fn set_position(&self, position: (i32, i32)) {
        self.output
            .change_current_state(None, None, None, Some(position.into()));
    }

    pub(super) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
    }

    pub(super) fn pause(&mut self) {
        self.page_flip_pending = false;
        self.redraw_pending = true;
        self.compositor.reset_buffer_ages();
    }

    pub(super) fn resume(&mut self) -> Result<(), ScanoutError> {
        self.page_flip_pending = false;
        self.redraw_pending = true;
        self.compositor.reset_state().map_err(ScanoutError::Reset)?;
        self.compositor.reset_buffers();
        Ok(())
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
    ) -> Result<RenderOutcome, ScanoutError> {
        if self.page_flip_pending {
            self.redraw_pending = true;
            return Ok(RenderOutcome::Deferred);
        }

        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let elements = self.cursor_renderer.scene_elements(
            renderer,
            surfaces,
            cursor,
            geometry,
            &self.output.name(),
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
        self.page_flip_pending = true;
        Ok(RenderOutcome::Queued)
    }

    pub(super) fn complete_page_flip(&mut self) -> Result<FrameCompletion, ScanoutError> {
        if !self.page_flip_pending {
            return Ok(FrameCompletion {
                submitted: false,
                redraw_pending: false,
                presentation_feedback: None,
            });
        }
        let presentation_feedback = self
            .compositor
            .frame_submitted()
            .map_err(|source| ScanoutError::FrameSubmitted(Box::new(source)))?;
        let submitted = presentation_feedback.is_some();
        self.page_flip_pending = false;
        Ok(FrameCompletion {
            submitted,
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

#[derive(Debug)]
pub(crate) enum ScanoutError {
    CreateSurface(smithay::backend::drm::DrmError),
    Gbm(BoxedError),
    Egl(BoxedError),
    Renderer(BoxedError),
    DmabufFeedback(BoxedError),
    MissingRenderNode,
    Compositor(BoxedError),
    Render(BoxedError),
    Sync(BoxedError),
    Queue(BoxedError),
    FrameSubmitted(BoxedError),
    Reset(smithay::backend::drm::DrmError),
}

impl fmt::Display for ScanoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if matches!(self, Self::MissingRenderNode) {
            return write!(
                formatter,
                "failed while finding the EGL render node: no render node is available"
            );
        }
        let operation = match self {
            Self::CreateSurface(_) => "creating the DRM surface",
            Self::Gbm(_) => "creating the GBM device",
            Self::Egl(_) => "initializing EGL",
            Self::Renderer(_) => "initializing the GLES renderer",
            Self::DmabufFeedback(_) => "building DMA-BUF feedback",
            Self::MissingRenderNode => unreachable!(),
            Self::Compositor(_) => "creating the DRM compositor",
            Self::Render(_) => "rendering the output frame",
            Self::Sync(_) => "waiting for GPU rendering",
            Self::Queue(_) => "queueing the output frame",
            Self::FrameSubmitted(_) => "completing the page flip",
            Self::Reset(_) => "resetting the DRM compositor after session resume",
        };
        write!(
            formatter,
            "failed while {operation}: {}",
            self.source_error()
        )
    }
}

impl Error for ScanoutError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::MissingRenderNode => None,
            _ => Some(self.source_error()),
        }
    }
}

impl ScanoutError {
    fn source_error(&self) -> &(dyn Error + 'static) {
        match self {
            Self::CreateSurface(error) | Self::Reset(error) => error,
            Self::Gbm(error)
            | Self::Egl(error)
            | Self::Renderer(error)
            | Self::DmabufFeedback(error)
            | Self::Compositor(error)
            | Self::Render(error)
            | Self::Sync(error)
            | Self::Queue(error)
            | Self::FrameSubmitted(error) => error.as_ref(),
            Self::MissingRenderNode => {
                unreachable!("missing render node has no source error")
            }
        }
    }
}
