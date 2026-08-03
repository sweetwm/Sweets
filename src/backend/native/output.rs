use smithay::{
    backend::{
        allocator::{
            Fourcc,
            dmabuf::Dmabuf,
            gbm::{GbmAllocator, GbmBufferFlags},
        },
        drm::{
            DrmDevice, DrmDeviceFd, compositor::DrmCompositor,
            exporter::gbm::GbmFramebufferExporter,
        },
        renderer::{element::RenderElementStates, sync::SyncPoint},
    },
    desktop::utils::OutputPresentationFeedback,
    output::{Mode as OutputMode, Output, OutputModeSource, PhysicalProperties, Scale, Subpixel},
    reexports::drm::control::{Mode, connector, crtc},
    utils::{Logical, Size},
};
use tracing::info;

use super::{
    error::ScanoutError,
    frame_security::PendingPageFlip,
    gpu::{NativeGpu, SurfaceDmabufFeedback},
    planes::PlanePolicyInputs,
    profile::RenderProfiler,
};
use crate::rendering::{CursorRenderer, CursorSnapshot};

mod render;

type ScanoutCompositor = DrmCompositor<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    OutputPresentationFeedback,
    DrmDeviceFd,
>;

struct DisplayFrameCapture {
    buffer: Dmabuf,
    sync: SyncPoint,
}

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

pub(super) struct OutputRenderState {
    pub(super) states: RenderElementStates,
    pub(super) dmabuf_feedback: SurfaceDmabufFeedback,
}

pub(super) struct OutputRenderResult {
    pub(super) outcome: RenderOutcome,
    pub(super) state: Option<OutputRenderState>,
}

pub(super) struct NativeOutput {
    name: String,
    connector: connector::Handle,
    mode: Mode,
    mode_preferred: bool,
    crtc: crtc::Handle,
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    logical_size: Size<i32, Logical>,
    output: Output,
    cursor_renderer: CursorRenderer,
    compositor: ScanoutCompositor,
    dmabuf_feedback: SurfaceDmabufFeedback,
    clear_color: [f32; 4],
    page_flip: PendingPageFlip,
    redraw_pending: bool,
    resume_requires_frame_discard: bool,
    powered: bool,
    last_plane_policy_inputs: Option<PlanePolicyInputs>,
    last_primary_scanout: Option<bool>,
    last_hardware_cursor: Option<bool>,
    display_frame_capture: Option<DisplayFrameCapture>,
    display_frame_capture_logged: bool,
    profiler: RenderProfiler,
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
        let render_node = gpu.render_node();
        let allocator = GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING,
        );
        let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node.into());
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
        let primary_plane_formats = compositor.surface().plane_info().formats.clone();
        let dmabuf_feedback = gpu.surface_feedback(device.device_id(), &primary_plane_formats)?;
        info!(
            output = candidate.name,
            swapchain_format = ?compositor.format(),
            primary_formats = primary_plane_formats.iter().count(),
            cursor_width = device.cursor_size().w,
            cursor_height = device.cursor_size().h,
            "initialized DRM output planes"
        );

        let profiler = RenderProfiler::new(&output);
        let mut output = Self {
            name: candidate.name,
            connector: candidate.handle,
            mode,
            mode_preferred: desired.mode.preferred,
            crtc,
            scale,
            transform,
            logical_size: desired.logical_size().into(),
            output,
            cursor_renderer: CursorRenderer::new(),
            compositor,
            dmabuf_feedback,
            clear_color,
            page_flip: PendingPageFlip::default(),
            redraw_pending: false,
            resume_requires_frame_discard: false,
            powered: initial.powered,
            last_plane_policy_inputs: None,
            last_primary_scanout: None,
            last_hardware_cursor: None,
            display_frame_capture: None,
            display_frame_capture_logged: false,
            profiler,
        };
        if initial.powered {
            let cursor = CursorSnapshot {
                location: (0.0, 0.0).into(),
                image: smithay::input::pointer::CursorImageStatus::Hidden,
                theme: crate::cursor::CursorThemeSnapshot::empty(),
                dnd_icon: None,
            };
            let _ = output.render(gpu.renderer(), &[], &cursor, false, false)?;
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

    pub(super) fn configured_scale(&self) -> sweets_config::MonitorScale {
        self.scale
    }

    pub(super) fn configured_transform(&self) -> sweets_config::MonitorTransform {
        self.transform
    }

    pub(super) fn advertised_mode(&self) -> crate::backend::AdvertisedMode {
        let mode = OutputMode::from(self.mode);
        crate::backend::AdvertisedMode {
            size: (mode.size.w, mode.size.h),
            refresh_millihertz: mode.refresh,
            preferred: self.mode_preferred,
        }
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
        self.reset_plane_tracking();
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
        self.resume_requires_frame_discard |= self.page_flip.take_pending();
        self.redraw_pending = self.powered;
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
    }

    pub(super) fn resume(&mut self) -> Result<(), ScanoutError> {
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        if self.resume_requires_frame_discard {
            self.compositor
                .clear()
                .map_err(ScanoutError::DiscardInterruptedFrame)?;
        }
        self.compositor.reset_state().map_err(ScanoutError::Reset)?;
        self.compositor.reset_buffers();
        self.reset_plane_tracking();
        if !self.powered {
            self.compositor.clear().map_err(ScanoutError::Power)?;
        }
        self.resume_requires_frame_discard = false;
        Ok(())
    }

    pub(super) fn retry_session_recovery(&mut self) -> Result<(), ScanoutError> {
        self.resume_requires_frame_discard = true;
        self.resume()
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
        self.reset_plane_tracking();
        Ok(true)
    }

    fn reset_plane_tracking(&mut self) {
        self.last_plane_policy_inputs = None;
        self.last_primary_scanout = None;
        self.last_hardware_cursor = None;
        self.display_frame_capture = None;
        self.profiler.reset(&self.output);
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
