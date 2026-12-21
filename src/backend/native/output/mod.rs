use std::time::Instant;

use smithay::{
    backend::{
        allocator::{
            Fourcc,
            dmabuf::Dmabuf,
            gbm::{GbmAllocator, GbmBufferFlags},
        },
        drm::{
            DrmDevice, DrmDeviceFd, VrrSupport, compositor::DrmCompositor,
            exporter::gbm::GbmFramebufferExporter,
        },
        renderer::{element::RenderElementStates, sync::SyncPoint},
    },
    desktop::utils::OutputPresentationFeedback,
    output::{Mode as OutputMode, Output, OutputModeSource, PhysicalProperties, Scale, Subpixel},
    reexports::drm::{
        Device as _, DriverCapability,
        control::{Mode, connector, crtc},
    },
    utils::{Logical, Size},
};
use tracing::{info, warn};

use super::{
    error::ScanoutError,
    frame_security::PendingPageFlip,
    gpu::{NativeGpu, SurfaceDmabufFeedback},
    planes::PlanePolicyInputs,
    profile::RenderProfiler,
};
use crate::{
    frame::PlaneAssignment,
    rendering::{CursorSnapshot, OutputSceneRenderer, ViewImageCache, color::HdrComposition},
};

mod colorimetry;
mod hdr;
mod render;
mod rgb_range;
mod swapchain;

pub(super) use colorimetry::{hdr_supported, target_volume};
pub(super) use rgb_range::supports_rgb_range;

type ScanoutCompositor = DrmCompositor<
    swapchain::SwapchainAllocator,
    GbmFramebufferExporter<DrmDeviceFd>,
    NativeFrame,
    DrmDeviceFd,
>;

// smithay tests these in order and may use the matching opaque KMS format when
// the primary plane cannot scan out the alpha-bearing swapchain format.
const SUPPORTED_COLOR_FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Abgr8888];

struct DisplayFrameCapture {
    needs_capture_composition: bool,
    buffer: Dmabuf,
    sync: SyncPoint,
}

pub(super) struct ConnectorCandidate {
    pub(super) handle: connector::Handle,
    pub(super) name: String,
    pub(super) identity: super::edid::EdidIdentity,
    pub(super) color: super::edid::ColorCharacteristics,
    pub(super) internal: bool,
    pub(super) physical_size_mm: Option<(u32, u32)>,
    pub(super) subpixel: Subpixel,
    pub(super) modes: Vec<Mode>,
    pub(super) compatible_crtcs: Vec<crtc::Handle>,
    pub(super) kernel_crtc: Option<crtc::Handle>,
}

pub(super) struct InitialOutputState {
    pub(super) output: Option<Output>,
    pub(super) powered: bool,
    pub(super) render_config: sweets_config::NativeRenderConfig,
    /// `SWEETS_DEBUG_FORCE_HDR_RENDER` names this output
    pub(super) force_hdr_render: bool,
    pub(super) background: sweets_config::Background,
    pub(super) artwork: Option<crate::config::artwork::Artwork>,
}

pub(crate) struct FrameCompletion {
    pub(crate) frame: Option<NativeFrame>,
    pub(crate) secure: bool,
    pub(crate) adaptive_sync: bool,
    pub(crate) submission: Option<smithay::backend::drm::compositor::Submission>,
    pub(crate) redraw_pending: bool,
}

pub(crate) struct NativeFrame {
    pub(crate) presentation_feedback: OutputPresentationFeedback,
    pub(crate) planes: PlaneAssignment,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RenderOutcome {
    Queued,
    Deferred,
    QueueRetry,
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
    pub(super) tearing: Option<super::render::TearingObservation>,
    pub(super) resize_failed: bool,
    pub(super) opening_failed: bool,
    pub(super) closing_failed: bool,
    pub(super) animation_resources: Option<crate::rendering::AnimationSnapshotStats>,
}

const QUEUE_RETRY_LIMIT: u8 = 3;

#[derive(Default)]
struct QueueRecovery {
    consecutive_failures: u8,
    deadline: Option<Instant>,
}

impl QueueRecovery {
    fn is_waiting(&self) -> bool {
        self.deadline.is_some()
    }

    fn permit_retry(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|deadline| deadline <= now) {
            self.deadline = None;
            return true;
        }
        false
    }

    fn record_failure(&mut self, deadline: Instant) -> Option<u8> {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let attempt =
            (self.consecutive_failures <= QUEUE_RETRY_LIMIT).then_some(self.consecutive_failures);
        self.deadline = attempt.map(|_| deadline);
        attempt
    }

    fn confirm_progress(&mut self) -> u8 {
        let attempts = self.consecutive_failures;
        self.reset();
        attempts
    }

    fn reset(&mut self) {
        self.consecutive_failures = 0;
        self.deadline = None;
    }
}

pub(super) struct NativeOutput {
    name: String,
    connector: connector::Handle,
    mode: Mode,
    mode_preferred: bool,
    crtc: crtc::Handle,
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    adaptive_sync_mode: sweets_config::AdaptiveSyncMode,
    allow_tearing: bool,
    tearing_capability: sweets_ipc::TearingCapability,
    last_tearing_fallback: Option<sweets_ipc::TearingFallback>,
    max_render_time: Option<sweets_config::MaxRenderTime>,
    rgb_range: sweets_config::RgbRange,
    logical_size: Size<i32, Logical>,
    output: Output,
    scene_renderer: OutputSceneRenderer,
    compositor: ScanoutCompositor,
    swapchain: swapchain::SwapchainPreference,
    dmabuf_feedback: SurfaceDmabufFeedback,
    clear_color: [f32; 4],
    global_background: sweets_config::Background,
    background_override: Option<sweets_config::Background>,
    page_flip: PendingPageFlip,
    redraw_pending: bool,
    queue_recovery: QueueRecovery,
    resume_requires_frame_discard: bool,
    powered: bool,
    render_config: sweets_config::NativeRenderConfig,
    last_plane_policy_inputs: Option<PlanePolicyInputs>,
    last_primary_scanout: Option<bool>,
    last_hardware_cursor: Option<bool>,
    display_frame_capture: Option<DisplayFrameCapture>,
    display_frame_capture_logged: bool,
    /// present when the output renders through the HDR encoder
    hdr: Option<HdrComposition>,
    /// the infoframe while the connector signals HDR10; `None` under the debug render
    hdr_metadata: Option<colorimetry::Infoframe>,
    /// the connector was returned to SDR for another DRM master
    hdr_released: bool,
    /// SDR white on the HDR encoder; inert while the output renders SDR
    sdr_brightness: sweets_config::SdrBrightness,
    profiler: RenderProfiler,
}

impl NativeOutput {
    /// collects pending client-buffer copy completions
    pub(super) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        self.scene_renderer.take_retained_copy_fences()
    }

    pub(super) fn new(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        scanout: (crtc::Handle, Mode),
        desired: &crate::backend::output_config::DesiredOutputState,
        initial: InitialOutputState,
    ) -> Result<Self, ScanoutError> {
        let (_, mode) = scanout;
        let output_transform = crate::backend::output_config::smithay_transform(desired.transform);
        let signalled = desired
            .hdr
            .then(|| colorimetry::infoframe(&candidate.color));
        let hdr = if initial.force_hdr_render || signalled.is_some() {
            if initial.force_hdr_render {
                warn!(
                    output = candidate.name,
                    "rendering HDR without HDR signalling (SWEETS_DEBUG_FORCE_HDR_RENDER)"
                );
            }
            let (renderer, _) = gpu.render_context();
            let space = hdr::space(mode, desired.scale.as_f64(), output_transform);
            Some(hdr::composition(
                renderer,
                &candidate.name,
                space,
                desired.sdr_brightness,
            )?)
        } else {
            None
        };
        let connector = candidate.handle;
        let name = candidate.name.clone();
        let rollback = colorimetry::prepare(device, &candidate, signalled.as_ref())
            .map_err(|source| ScanoutError::HdrSignalling(Box::new(source)))?;
        let result = Self::build(
            device,
            gpu,
            candidate,
            scanout,
            desired,
            initial,
            (hdr, signalled),
        );
        if result.is_err()
            && let Some(rollback) = rollback
        {
            colorimetry::roll_back(device, connector, &name, rollback);
        }
        result
    }

    /// everything after the connector colour write, which a failure here must undo
    fn build(
        device: &mut DrmDevice,
        gpu: &mut NativeGpu,
        candidate: ConnectorCandidate,
        scanout: (crtc::Handle, Mode),
        desired: &crate::backend::output_config::DesiredOutputState,
        initial: InitialOutputState,
        (hdr, hdr_metadata): (Option<HdrComposition>, Option<colorimetry::Infoframe>),
    ) -> Result<Self, ScanoutError> {
        let (crtc, mode) = scanout;
        let scale = desired.scale;
        let transform = desired.transform;
        let output_transform = crate::backend::output_config::smithay_transform(transform);
        rgb_range::apply_rgb_range(device, candidate.handle, &candidate.name, desired.rgb_range)?;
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
        let mut compositor = DrmCompositor::new(
            OutputModeSource::Auto(output.downgrade()),
            surface,
            None,
            swapchain::SwapchainAllocator::ordinary(allocator.clone()),
            exporter,
            if hdr.is_some() {
                hdr::SWAPCHAIN_FORMATS
            } else {
                SUPPORTED_COLOR_FORMATS
            },
            renderer_formats,
            device.cursor_size(),
            Some(gbm),
        )
        .map_err(|source| ScanoutError::Compositor(Box::new(source)))?;
        if hdr.is_some() {
            hdr::neutral_gamma(device, crtc)?;
        }
        let adaptive_sync_support = configure_adaptive_sync(
            &mut compositor,
            candidate.handle,
            desired.initial_adaptive_sync_enabled(),
        )?;
        let primary_plane_formats = compositor.surface().plane_info().formats.clone();
        let dmabuf_feedback = gpu.surface_feedback(device.device_id(), &primary_plane_formats)?;
        info!(
            output = candidate.name,
            swapchain_format = ?compositor.format(),
            primary_formats = primary_plane_formats.iter().count(),
            cursor_width = device.cursor_size().w,
            cursor_height = device.cursor_size().h,
            adaptive_sync_supported = adaptive_sync_support != VrrSupport::NotSupported,
            adaptive_sync_enabled = compositor.vrr_enabled(),
            "initialized DRM output planes"
        );

        let profiler = RenderProfiler::new(&output);
        let background = desired.background.as_ref().unwrap_or(&initial.background);
        let tearing_capability = if cfg!(target_os = "linux") && device.is_atomic() {
            match device.get_driver_capability(DriverCapability::AtomicASyncPageFlip) {
                Ok(0) => sweets_ipc::TearingCapability::Unsupported,
                Ok(_) => sweets_ipc::TearingCapability::Supported,
                Err(error) => {
                    tracing::debug!(output = candidate.name, %error, "atomic async capability probe failed");
                    sweets_ipc::TearingCapability::Unknown
                }
            }
        } else {
            sweets_ipc::TearingCapability::Unsupported
        };
        let swapchain = swapchain::SwapchainPreference::new(
            allocator,
            desired.allow_tearing
                && hdr.is_none()
                && tearing_capability == sweets_ipc::TearingCapability::Supported,
        );
        let mut output = Self {
            name: candidate.name,
            connector: candidate.handle,
            mode,
            mode_preferred: desired.mode.preferred,
            crtc,
            scale,
            transform,
            adaptive_sync_mode: desired.adaptive_sync_mode,
            allow_tearing: desired.allow_tearing,
            tearing_capability,
            last_tearing_fallback: None,
            max_render_time: desired.max_render_time,
            rgb_range: desired.rgb_range,
            logical_size: desired.logical_size().into(),
            output,
            // the bootstrap frame precedes compositor lock policy on hotplug
            // keep user artwork out until the first policy-owned scene
            scene_renderer: OutputSceneRenderer::with_background(background, None),
            compositor,
            swapchain,
            dmabuf_feedback,
            clear_color: background.clear_color().as_f32(),
            global_background: initial.background,
            background_override: desired.background.clone(),
            page_flip: PendingPageFlip::default(),
            redraw_pending: false,
            queue_recovery: QueueRecovery::default(),
            resume_requires_frame_discard: false,
            powered: initial.powered,
            render_config: initial.render_config,
            last_plane_policy_inputs: None,
            last_primary_scanout: None,
            last_hardware_cursor: None,
            display_frame_capture: None,
            display_frame_capture_logged: false,
            hdr,
            hdr_metadata,
            hdr_released: false,
            sdr_brightness: desired.sdr_brightness,
            profiler,
        };
        if initial.powered {
            let cursor = CursorSnapshot {
                location: (0.0, 0.0).into(),
                image: smithay::input::pointer::CursorImageStatus::Hidden,
                theme: crate::cursor::CursorThemeSnapshot::empty(),
                dnd_icon: None,
            };
            // Snapshot retirement needs the policy scene.
            let _ = output.render(
                gpu.renderer(),
                &ViewImageCache::new(false),
                &[],
                &cursor,
                crate::rendering::DisplayMode::Normal,
                &super::render::NativeRenderTarget {
                    output: output.output.clone(),
                    fullscreen: false,
                    tearing: crate::rendering::TearingIntent::blocked(
                        sweets_ipc::TearingFallback::Transition,
                    ),
                },
            )?;
        } else {
            output.compositor.clear().map_err(ScanoutError::Power)?;
        }
        output.set_background_artwork(initial.artwork.as_ref());
        Ok(output)
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn crtc(&self) -> crtc::Handle {
        self.crtc
    }

    /// whether this output can keep scanning out for the requested state
    pub(super) fn matches_scanout(
        &self,
        candidate: &ConnectorCandidate,
        mode: Mode,
        rgb_range: sweets_config::RgbRange,
        hdr: bool,
    ) -> bool {
        // comparing the infoframe also rebuilds for a different HDR monitor on the same connector
        self.connector == candidate.handle
            && self.mode == mode
            && self.rgb_range == rgb_range
            && self.hdr_metadata == hdr.then(|| colorimetry::infoframe(&candidate.color))
            && candidate.compatible_crtcs.contains(&self.crtc)
    }

    pub(super) fn rgb_range(&self) -> sweets_config::RgbRange {
        self.rgb_range
    }

    /// rewrites the configured range after another session may have changed it
    pub(super) fn restore_rgb_range(&self, device: &DrmDevice) -> Result<(), ScanoutError> {
        rgb_range::apply_rgb_range(device, self.connector, &self.name, self.rgb_range)
    }

    /// rewrites this output's colour signalling after another session may have changed it
    pub(super) fn restore_color(&mut self, device: &DrmDevice) -> Result<(), ScanoutError> {
        colorimetry::restore(
            device,
            self.connector,
            &self.name,
            self.hdr_metadata.as_ref(),
        )
        .map_err(|source| ScanoutError::HdrSignalling(Box::new(source)))?;
        self.hdr_released = false;
        Ok(())
    }

    /// signals HDR again before a frame if a VT switch released it but never happened
    pub(super) fn reacquire_hdr_signalling(
        &mut self,
        device: &DrmDevice,
    ) -> Result<(), ScanoutError> {
        if self.hdr_released {
            self.restore_color(device)?;
        }
        Ok(())
    }

    /// blanks an HDR output and returns its connector to SDR before another DRM master takes over
    pub(super) fn release_hdr_signalling(&mut self, device: &DrmDevice) {
        if self.hdr_metadata.is_none() {
            return;
        }
        // a PQ frame must not stay on screen once the connector says SDR
        if let Err(error) = self.compositor.clear() {
            warn!(output = self.name, %error, "failed to blank an HDR output before leaving HDR");
        }
        colorimetry::restore_sdr(device, self.connector, &self.name);
        self.hdr_released = true;
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
    }

    pub(super) fn hdr_signalling(&self) -> bool {
        self.hdr_metadata.is_some()
    }

    pub(super) fn hdr_active(&self) -> bool {
        self.hdr.is_some()
    }

    pub(super) fn sdr_brightness(&self) -> sweets_config::SdrBrightness {
        self.sdr_brightness
    }

    pub(super) fn scanout_format(&self) -> smithay::backend::allocator::Fourcc {
        self.compositor.format()
    }

    /// clears a ramp another session may have left before HDR rendering resumes
    pub(super) fn restore_neutral_gamma(&self, device: &DrmDevice) -> Result<(), ScanoutError> {
        if self.hdr.is_some() {
            hdr::neutral_gamma(device, self.crtc)?;
        }
        Ok(())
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

    pub(super) fn adaptive_sync_enabled(&self) -> bool {
        self.compositor.vrr_enabled()
    }

    pub(super) fn allow_tearing(&self) -> bool {
        self.allow_tearing
    }

    pub(super) fn tearing_capability(&self) -> sweets_ipc::TearingCapability {
        self.tearing_capability
    }

    pub(super) fn max_render_time(&self) -> Option<sweets_config::MaxRenderTime> {
        self.max_render_time
    }

    pub(super) fn adaptive_sync_mode(&self) -> sweets_config::AdaptiveSyncMode {
        self.adaptive_sync_mode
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
    ) -> Result<bool, ScanoutError> {
        // An unchanged on-demand policy keeps the VRR state of the rendered scene.
        let adaptive_sync_changed = if self.adaptive_sync_mode
            == sweets_config::AdaptiveSyncMode::OnDemand
            && self.adaptive_sync_mode == desired.adaptive_sync_mode
        {
            false
        } else {
            self.apply_adaptive_sync(desired.initial_adaptive_sync_enabled())?
        };
        self.adaptive_sync_mode = desired.adaptive_sync_mode;
        let tearing_changed = self.allow_tearing != desired.allow_tearing;
        self.allow_tearing = desired.allow_tearing;
        if tearing_changed
            && self.hdr.is_none()
            && self.tearing_capability == sweets_ipc::TearingCapability::Supported
        {
            self.swapchain.schedule();
        }
        let deadline_changed = self.max_render_time != desired.max_render_time;
        self.max_render_time = desired.max_render_time;
        if deadline_changed || tearing_changed {
            self.redraw_pending = self.powered;
        }
        // a background-only change must reach the scene before the geometry early return
        self.background_override = desired.background.clone();
        let background_changed = self.refresh_background();
        if background_changed {
            self.redraw_pending = self.powered;
        }
        let brightness_changed =
            self.hdr.is_some() && self.sdr_brightness != desired.sdr_brightness;
        self.sdr_brightness = desired.sdr_brightness;
        if brightness_changed {
            // the encoder re-encodes the whole frame by itself; it only needs one
            self.redraw_pending = self.powered;
            info!(
                output = self.name,
                sdr_white = self.sdr_brightness.nits(),
                "changed HDR reference white"
            );
        }
        let changed =
            adaptive_sync_changed || background_changed || brightness_changed || deadline_changed;
        if self.scale == desired.scale && self.transform == desired.transform {
            return Ok(changed);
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
        Ok(true)
    }

    pub(super) fn apply_adaptive_sync(&mut self, enabled: bool) -> Result<bool, ScanoutError> {
        if self.compositor.vrr_enabled() == enabled {
            return Ok(false);
        }
        configure_adaptive_sync(&mut self.compositor, self.connector, enabled)?;
        self.redraw_pending = true;
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
        Ok(true)
    }

    pub(super) fn set_position(&self, position: (i32, i32)) {
        self.output
            .change_current_state(None, None, None, Some(position.into()));
    }

    /// replaces the desktop-wide background this output falls back to
    pub(super) fn set_background(&mut self, background: &sweets_config::Background) {
        self.global_background = background.clone();
        self.refresh_background();
    }

    pub(super) fn set_background_artwork(
        &mut self,
        artwork: Option<&crate::config::artwork::Artwork>,
    ) {
        if self.scene_renderer.set_background_artwork(artwork) {
            self.redraw_pending = self.powered;
        }
    }

    /// force a fresh frame so KMS retires an assigned cursor plane on reload
    pub(super) fn replace_render_config(&mut self, config: sweets_config::NativeRenderConfig) {
        self.render_config = config;
        self.redraw_pending = self.powered;
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
    }

    fn refresh_background(&mut self) -> bool {
        let effective = self
            .background_override
            .as_ref()
            .unwrap_or(&self.global_background);
        let changed = self.scene_renderer.set_background(effective);
        self.clear_color = effective.clear_color().as_f32();
        changed
    }

    pub(super) fn pause(&mut self) {
        self.scene_renderer.release_optimized_blur();
        self.resume_requires_frame_discard |= self.page_flip.take_pending();
        self.redraw_pending = self.powered;
        self.queue_recovery.reset();
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
    }

    pub(super) fn invalidate_scene_resources(&mut self) {
        self.scene_renderer.release_optimized_blur();
        self.display_frame_capture = None;
        self.compositor.reset_buffer_ages();
        self.last_plane_policy_inputs = None;
        self.last_primary_scanout = None;
        self.last_hardware_cursor = None;
    }

    pub(super) fn resume(&mut self) -> Result<(), ScanoutError> {
        self.page_flip.clear();
        self.redraw_pending = self.powered;
        self.queue_recovery.reset();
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
        if !powered {
            self.scene_renderer.release_optimized_blur();
            self.scene_renderer.clear_damage_overlay();
        }
        self.page_flip.clear();
        self.redraw_pending = powered;
        self.queue_recovery.reset();
        self.compositor.reset_buffer_ages();
        self.reset_plane_tracking();
        Ok(true)
    }

    fn reset_plane_tracking(&mut self) {
        self.last_tearing_fallback = None;
        self.last_plane_policy_inputs = None;
        self.last_primary_scanout = None;
        self.last_hardware_cursor = None;
        self.display_frame_capture = None;
        self.profiler.reset(&self.output);
    }

    fn recover_transient_queue_failure(
        &mut self,
        source: ScanoutError,
    ) -> Result<OutputRenderResult, ScanoutError> {
        self.redraw_pending = true;
        // smithay consumes the prepared frame before submitting it to KMS, so
        // the clock retry must render a fresh frame instead of re-queueing.
        let interval = crate::frame::refresh_interval(OutputMode::from(self.mode).refresh);
        let Some(attempt) = self
            .queue_recovery
            .record_failure(Instant::now() + interval)
        else {
            return Err(source);
        };
        warn!(
            output = self.name,
            attempt,
            retry_limit = QUEUE_RETRY_LIMIT,
            %source,
            "transient DRM page-flip queue failure; preserving the presented frame and retrying on the output clock"
        );
        Ok(OutputRenderResult {
            outcome: RenderOutcome::QueueRetry,
            state: None,
            tearing: None,
            resize_failed: false,
            opening_failed: false,
            closing_failed: false,
            animation_resources: None,
        })
    }

    fn confirm_queue_progress(&mut self) {
        let attempts = self.queue_recovery.confirm_progress();
        if attempts == 0 {
            return;
        }
        info!(
            output = self.name,
            attempts, "native page-flip queue recovered"
        );
    }

    pub(super) fn queue_retry_deadline(&self) -> Option<Instant> {
        self.queue_recovery.deadline
    }

    pub(super) fn permit_queue_retry(&mut self, now: Instant) -> bool {
        self.queue_recovery.permit_retry(now)
    }
}

fn configure_adaptive_sync(
    compositor: &mut ScanoutCompositor,
    connector: connector::Handle,
    enabled: bool,
) -> Result<VrrSupport, ScanoutError> {
    let support = compositor
        .vrr_supported(connector)
        .map_err(|source| ScanoutError::AdaptiveSync(Box::new(source)))?;
    if enabled && support == VrrSupport::NotSupported {
        return Err(ScanoutError::AdaptiveSyncUnsupported);
    }
    if compositor.vrr_enabled() != enabled {
        compositor
            .use_vrr(enabled)
            .map_err(|source| ScanoutError::AdaptiveSync(Box::new(source)))?;
    }
    Ok(support)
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{QUEUE_RETRY_LIMIT, QueueRecovery};

    #[test]
    fn queue_recovery_waits_for_each_retry_clock_and_is_bounded() {
        let mut recovery = QueueRecovery::default();
        let deadline = Instant::now() + Duration::from_millis(16);

        for attempt in 1..=QUEUE_RETRY_LIMIT {
            assert_eq!(recovery.record_failure(deadline), Some(attempt));
            assert!(recovery.is_waiting());
            assert!(recovery.permit_retry(deadline));
            assert!(!recovery.is_waiting());
        }
        assert_eq!(recovery.record_failure(deadline), None);
        assert!(!recovery.is_waiting());
    }

    #[test]
    fn queue_progress_resets_the_consecutive_failure_budget() {
        let mut recovery = QueueRecovery::default();
        let deadline = Instant::now();
        assert_eq!(recovery.record_failure(deadline), Some(1));

        assert_eq!(recovery.confirm_progress(), 1);
        assert!(!recovery.is_waiting());
        assert_eq!(recovery.record_failure(deadline), Some(1));
    }

    #[test]
    fn mixed_refresh_retries_stay_gated_until_their_own_deadlines() {
        let start = Instant::now();
        let slow_deadline = start + crate::frame::refresh_interval(60_000);
        for offset_ms in [0, 15] {
            let fast_deadline =
                start + Duration::from_millis(offset_ms) + crate::frame::refresh_interval(144_000);
            let mut slow = QueueRecovery::default();
            let mut fast = QueueRecovery::default();
            assert_eq!(slow.record_failure(slow_deadline), Some(1));
            assert_eq!(fast.record_failure(fast_deadline), Some(1));

            let first_wake = slow_deadline.min(fast_deadline);
            assert_eq!(slow.permit_retry(first_wake), slow_deadline == first_wake);
            assert_eq!(fast.permit_retry(first_wake), fast_deadline == first_wake);
            let second_wake = slow_deadline.max(fast_deadline);
            assert_eq!(slow.permit_retry(second_wake), slow_deadline == second_wake);
            assert_eq!(fast.permit_retry(second_wake), fast_deadline == second_wake);
            assert!(!slow.is_waiting());
            assert!(!fast.is_waiting());
        }
    }
}
