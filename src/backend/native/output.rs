use std::{error::Error, fmt};

use smithay::{
    backend::{
        allocator::{
            Fourcc,
            dmabuf::Dmabuf,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd,
            compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
        },
        egl::{EGLContext, EGLDisplay},
        renderer::{Bind, gles::GlesRenderer},
    },
    output::{Mode as OutputMode, Output, OutputModeSource, PhysicalProperties, Scale, Subpixel},
    reexports::drm::control::{Mode, connector, crtc},
    utils::{Logical, Size, Transform},
};

use crate::{
    rendering::{CursorRenderer, CursorSnapshot, output_geometry},
    shell::SceneSurface,
};

type ScanoutCompositor =
    DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
type BoxedError = Box<dyn Error + Send + Sync>;

pub(super) struct ConnectorCandidate {
    pub(super) handle: connector::Handle,
    pub(super) name: String,
    pub(super) physical_size_mm: Option<(u32, u32)>,
    pub(super) subpixel: Subpixel,
    pub(super) mode: Mode,
    pub(super) compatible_crtcs: Vec<crtc::Handle>,
}

pub(crate) struct FrameCompletion {
    pub(crate) submitted: bool,
    pub(crate) redraw_pending: bool,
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
    renderer: GlesRenderer,
    cursor_renderer: CursorRenderer,
    compositor: ScanoutCompositor,
    clear_color: [f32; 4],
    page_flip_pending: bool,
    redraw_pending: bool,
}

impl NativeOutput {
    pub(super) fn new(
        device: &mut DrmDevice,
        candidate: ConnectorCandidate,
        crtc: crtc::Handle,
        existing_output: Option<Output>,
        clear_color: [f32; 4],
    ) -> Result<Self, ScanoutError> {
        let surface = device
            .create_surface(crtc, candidate.mode, &[candidate.handle])
            .map_err(ScanoutError::CreateSurface)?;
        let gbm = GbmDevice::new(device.device_fd().clone())
            .map_err(|source| ScanoutError::Gbm(Box::new(source)))?;
        let egl_display = create_egl_display(gbm.clone())?;
        let egl_context =
            EGLContext::new(&egl_display).map_err(|source| ScanoutError::Egl(Box::new(source)))?;
        let renderer = create_gles_renderer(egl_context)?;
        let renderer_formats =
            <GlesRenderer as Bind<Dmabuf>>::supported_formats(&renderer).unwrap_or_default();
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
        );
        let exporter = GbmFramebufferExporter::new(gbm.clone(), None.into());
        let output = existing_output.unwrap_or_else(|| create_output(&candidate));
        let mode = OutputMode::from(candidate.mode);
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Integer(1)),
            None,
        );
        output.set_preferred(mode);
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
            mode: candidate.mode,
            crtc,
            output,
            renderer,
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
        let _ = output.render(&[], &cursor)?;
        Ok(output)
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn crtc(&self) -> crtc::Handle {
        self.crtc
    }

    pub(super) fn matches(&self, candidate: &ConnectorCandidate) -> bool {
        self.connector == candidate.handle
            && self.mode == candidate.mode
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
        surfaces: &[SceneSurface],
        cursor: &CursorSnapshot,
    ) -> Result<RenderOutcome, ScanoutError> {
        if self.page_flip_pending {
            self.redraw_pending = true;
            return Ok(RenderOutcome::Deferred);
        }

        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let elements = self.cursor_renderer.scene_elements(
            &mut self.renderer,
            surfaces,
            cursor,
            geometry,
            &self.output.name(),
        );
        let frame = self
            .compositor
            .render_frame(
                &mut self.renderer,
                &elements,
                self.clear_color,
                FrameFlags::empty(),
            )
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

        self.compositor
            .queue_frame(())
            .map_err(|source| ScanoutError::Queue(Box::new(source)))?;
        self.page_flip_pending = true;
        Ok(RenderOutcome::Queued)
    }

    pub(super) fn complete_page_flip(&mut self) -> Result<FrameCompletion, ScanoutError> {
        if !self.page_flip_pending {
            return Ok(FrameCompletion {
                submitted: false,
                redraw_pending: false,
            });
        }
        let submitted = self
            .compositor
            .frame_submitted()
            .map_err(|source| ScanoutError::FrameSubmitted(Box::new(source)))?
            .is_some();
        self.page_flip_pending = false;
        Ok(FrameCompletion {
            submitted,
            redraw_pending: std::mem::take(&mut self.redraw_pending),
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

#[allow(unsafe_code)]
fn create_egl_display(gbm: GbmDevice<DrmDeviceFd>) -> Result<EGLDisplay, ScanoutError> {
    // SAFETY: the GBM device comes from the session-owned DRM fd and is retained
    // by the allocator/compositor stack for the EGL display's entire use.
    unsafe { EGLDisplay::new(gbm) }.map_err(|source| ScanoutError::Egl(Box::new(source)))
}

#[allow(unsafe_code)]
fn create_gles_renderer(context: EGLContext) -> Result<GlesRenderer, ScanoutError> {
    // SAFETY: the context and renderer are created and used only on calloop's
    // compositor thread.
    unsafe { GlesRenderer::new(context) }.map_err(|source| ScanoutError::Renderer(Box::new(source)))
}

#[derive(Debug)]
pub(crate) enum ScanoutError {
    CreateSurface(smithay::backend::drm::DrmError),
    Gbm(BoxedError),
    Egl(BoxedError),
    Renderer(BoxedError),
    Compositor(BoxedError),
    Render(BoxedError),
    Sync(BoxedError),
    Queue(BoxedError),
    FrameSubmitted(BoxedError),
    Reset(smithay::backend::drm::DrmError),
}

impl fmt::Display for ScanoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let operation = match self {
            Self::CreateSurface(_) => "creating the DRM surface",
            Self::Gbm(_) => "creating the GBM device",
            Self::Egl(_) => "initializing EGL",
            Self::Renderer(_) => "initializing the GLES renderer",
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
        Some(self.source_error())
    }
}

impl ScanoutError {
    fn source_error(&self) -> &(dyn Error + 'static) {
        match self {
            Self::CreateSurface(error) | Self::Reset(error) => error,
            Self::Gbm(error)
            | Self::Egl(error)
            | Self::Renderer(error)
            | Self::Compositor(error)
            | Self::Render(error)
            | Self::Sync(error)
            | Self::Queue(error)
            | Self::FrameSubmitted(error) => error.as_ref(),
        }
    }
}
