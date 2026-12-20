use std::{error::Error as StdError, fmt, time::Instant};

use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        egl::EGLDevice,
        renderer::{
            ImportDma, ImportEgl,
            damage::OutputDamageTracker,
            gles::{GlesMapping, GlesRenderer},
        },
        winit::{self, WinitEventLoop, WinitGraphicsBackend},
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
        wayland_server::DisplayHandle,
        winit::{dpi::LogicalSize, window::WindowAttributes},
    },
    utils::{Clock, Logical, Monotonic, Size, Transform},
    wayland::{
        dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
        presentation::Refresh,
    },
};
use tracing::{debug, trace, warn};

use crate::{
    capture::{
        CaptureBuffer, CaptureDamageTracker, CaptureDmaConfig, CaptureOutcome, CaptureTarget,
    },
    desktop::{OutputPlacement, OutputPlacementInput},
    rendering::{
        BlurPass, CaptureRenderContext, CaptureRenderError, CursorSnapshot, DisplayMode,
        OutputSceneRenderer, SceneOutput, ViewImageCache, finish_capture_readback, output_geometry,
        render_capture, render_with_blur_fallback, take_presentation_feedback,
    },
    shell::SceneElement,
};

const REFRESH_MILLIHZ: i32 = 60_000;

pub(crate) struct NestedBackend {
    pub(super) graphics_info: sweets_ipc::GraphicsInfo,
    graphics: WinitGraphicsBackend<GlesRenderer>,
    output: Output,
    damage_tracker: OutputDamageTracker,
    scene_renderer: OutputSceneRenderer,
    view_images: ViewImageCache,
    clear_color: [f32; 4],
    global_background: sweets_config::Background,
    background_override: Option<sweets_config::Background>,
    allow_tearing: bool,
    max_render_time: Option<sweets_config::MaxRenderTime>,
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    logical_size: Size<i32, Logical>,
    started_at: Instant,
    presentation_sequence: u64,
    presented_secure: bool,
    powered: bool,
    runtime_monitor_override: bool,
}

impl NestedBackend {
    /// collects pending client-buffer copy completions
    pub(crate) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        self.scene_renderer.take_retained_copy_fences()
    }

    pub(crate) fn new(
        display: &DisplayHandle,
        background: sweets_config::Background,
        artwork: Option<crate::config::artwork::Artwork>,
    ) -> Result<(Self, WinitEventLoop), Error> {
        let attributes = WindowAttributes::default()
            .with_surface_size(LogicalSize::new(1280.0, 800.0))
            .with_title("Sweets");
        let (mut graphics, event_source) = winit::init_from_attributes::<GlesRenderer>(attributes)
            .context("initializing the nested winit backend")?;

        if let Err(error) = graphics.renderer().bind_wl_display(display) {
            trace!(%error, "legacy EGL Wayland display binding is unavailable");
        } else {
            debug!("bound the nested renderer to the Wayland display");
        }

        let output = Output::new(
            "sweets-nested-1".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Nested".to_owned(),
                serial_number: "Unknown".to_owned(),
            },
        );
        let mode = Mode {
            size: graphics.window_size(),
            refresh: REFRESH_MILLIHZ,
        };
        let scale = sweets_config::MonitorScale::default();
        let transform = sweets_config::MonitorTransform::default();
        output.change_current_state(
            Some(mode),
            // winit's framebuffer is vertically inverted relative to output
            // coordinates at this Smithay revision.
            Some(nested_transform(transform)),
            Some(Scale::Fractional(scale.as_f64())),
            Some((0, 0).into()),
        );
        output.set_preferred(mode);

        Ok((
            Self {
                graphics_info: crate::backend::diagnostics::collect(graphics.renderer(), "nested"),
                graphics,
                damage_tracker: OutputDamageTracker::from_output(&output),
                scene_renderer: OutputSceneRenderer::with_background(&background, artwork.as_ref()),
                view_images: ViewImageCache::new(crate::rendering::profile_render()),
                clear_color: background.clear_color().as_f32(),
                global_background: background,
                background_override: None,
                allow_tearing: false,
                max_render_time: None,
                scale,
                transform,
                logical_size: mode.size.to_logical(1),
                output,
                started_at: Instant::now(),
                presentation_sequence: 0,
                presented_secure: false,
                powered: true,
                runtime_monitor_override: false,
            },
            event_source,
        ))
    }

    pub(crate) fn output(&self) -> &Output {
        &self.output
    }

    pub(crate) fn logical_size(&self) -> Size<i32, Logical> {
        self.logical_size
    }

    pub(crate) fn physical_size(&self) -> Size<i32, smithay::utils::Physical> {
        self.graphics.window_size()
    }

    pub(crate) fn configured_transform(&self) -> Transform {
        desired_transform(self.transform)
    }

    pub(crate) fn apply_output_state(
        &mut self,
        desired: &crate::backend::output_config::DesiredOutputState,
    ) -> bool {
        // a background-only change must reach the scene before the geometry early return
        self.allow_tearing = desired.allow_tearing;
        self.max_render_time = desired.max_render_time;
        self.background_override = desired.background.clone();
        let background_changed = self.refresh_background();
        if self.scale == desired.scale && self.transform == desired.transform {
            return background_changed;
        }
        self.scale = desired.scale;
        self.transform = desired.transform;
        self.logical_size = desired.logical_size().into();
        self.output.change_current_state(
            None,
            Some(nested_transform(desired.transform)),
            Some(desired.smithay_scale()),
            None,
        );
        self.presented_secure = false;
        true
    }

    pub(crate) fn set_runtime_monitor_override(&mut self, active: bool) {
        self.runtime_monitor_override = active;
    }

    pub(crate) fn has_runtime_monitor_override(&self) -> bool {
        self.runtime_monitor_override
    }

    pub(crate) fn placement_inputs(&self) -> Vec<OutputPlacementInput> {
        let size = self.logical_size();
        vec![OutputPlacementInput::new(
            self.output.name(),
            (size.w, size.h),
        )]
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        let Some(placement) = placements
            .iter()
            .find(|placement| placement.name() == self.output.name())
        else {
            return false;
        };
        let current = self.output.current_location();
        if (current.x, current.y) == placement.location() {
            return false;
        }
        self.output
            .change_current_state(None, None, None, Some(placement.location().into()));
        true
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    pub(crate) fn request_redraw(&self) {
        if self.powered {
            self.graphics.window().request_redraw();
        }
    }

    pub(crate) fn set_output_power(&mut self, output_name: &str, powered: bool) -> Option<bool> {
        if output_name != self.output.name() {
            return None;
        }
        if self.powered == powered {
            return Some(false);
        }
        self.powered = powered;
        self.presented_secure = false;
        if !powered {
            self.scene_renderer.release_optimized_blur();
            self.scene_renderer.clear_damage_overlay();
        }
        if powered {
            self.damage_tracker = OutputDamageTracker::from_output(&self.output);
            self.request_redraw();
        }
        Some(true)
    }

    pub(crate) fn is_powered(&self) -> bool {
        self.powered
    }

    pub(crate) fn renderer_mut(&mut self) -> &mut GlesRenderer {
        self.graphics.renderer()
    }

    pub(crate) fn invalidate_scene_resources(&mut self) {
        self.scene_renderer.release_optimized_blur();
        self.damage_tracker = OutputDamageTracker::from_output(&self.output);
        self.presented_secure = false;
    }

    pub(crate) fn output_head_snapshot(&self) -> crate::backend::OutputHeadSnapshot {
        let mode = self.output.current_mode().unwrap_or(Mode {
            size: self.physical_size(),
            refresh: REFRESH_MILLIHZ,
        });
        let location = self.output.current_location();
        let properties = self.output.physical_properties();
        crate::backend::OutputHeadSnapshot {
            name: self.output.name(),
            description: format!(
                "{} - {} - {}",
                properties.make,
                properties.model,
                self.output.name()
            ),
            make: properties.make.clone(),
            model: properties.model.clone(),
            serial_number: properties.serial_number.clone(),
            physical_size_mm: (properties.size.w, properties.size.h),
            modes: vec![crate::backend::output_config::AdvertisedMode {
                size: (mode.size.w, mode.size.h),
                refresh_millihertz: mode.refresh,
                preferred: true,
            }],
            enabled: true,
            powered: self.powered,
            current_mode: crate::backend::output_config::AdvertisedMode {
                size: (mode.size.w, mode.size.h),
                refresh_millihertz: mode.refresh,
                preferred: true,
            },
            position: (location.x, location.y),
            scale: self.scale,
            transform: self.transform,
            adaptive_sync_supported: false,
            adaptive_sync_mode: sweets_config::AdaptiveSyncMode::Disabled,
            adaptive_sync: false,
            allow_tearing: self.allow_tearing,
            tearing_capability: sweets_ipc::TearingCapability::Unsupported,
            max_render_time: self.max_render_time,
            rgb_range: sweets_config::RgbRange::Auto,
            gamma_size: None,
            hdr_supported: false,
            hdr: false,
            hdr_signalling: false,
            color_volume: None,
            sdr_brightness: sweets_config::SdrBrightness::default(),
            scanout_format: None,
        }
    }

    /// replaces the desktop-wide background this output falls back to
    pub(crate) fn set_background(&mut self, background: sweets_config::Background) {
        self.global_background = background;
        self.refresh_background();
    }

    pub(crate) fn set_background_artwork(
        &mut self,
        artwork: Option<crate::config::artwork::Artwork>,
    ) {
        if self.scene_renderer.set_background_artwork(artwork.as_ref()) {
            self.request_redraw();
        }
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

    pub(crate) fn shm_formats(
        &mut self,
    ) -> Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format> {
        smithay::backend::renderer::ImportMemWl::shm_formats(self.graphics.renderer()).collect()
    }

    pub(crate) fn dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        let renderer = self.graphics.renderer();
        let feedback = (|| {
            let device = EGLDevice::device_for_display(renderer.egl_context().display())
                .context("finding the nested EGL device")?;
            let node = device
                .try_get_render_node()
                .context("finding the nested render node")?
                .ok_or_else(|| std::io::Error::other("EGL has no render node"))
                .context("finding the nested render node")?;
            DmabufFeedbackBuilder::new(node.dev_id(), renderer.dmabuf_formats())
                .build()
                .context("building nested DMA-BUF feedback")
        })();
        match feedback {
            Ok(feedback) => Some(feedback),
            Err(error) => {
                warn!(%error, "nested DMA-BUF is unavailable; retaining SHM support");
                None
            }
        }
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self.graphics.renderer().import_dmabuf(dmabuf, None) {
            Ok(_) => true,
            Err(error) => {
                debug!(%error, "nested renderer rejected DMA-BUF import");
                false
            }
        }
    }

    pub(crate) fn capture_dma_config(&mut self) -> Option<CaptureDmaConfig> {
        let renderer = self.graphics.renderer();
        let device = EGLDevice::device_for_display(renderer.egl_context().display()).ok()?;
        let node = device.try_get_render_node().ok().flatten()?;
        Some(CaptureDmaConfig {
            node,
            formats: renderer.dmabuf_formats(),
        })
    }

    pub(crate) fn capture(
        &mut self,
        scene: &crate::protocol::CaptureScene,
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut CaptureDamageTracker>,
    ) -> Result<CaptureOutcome, CaptureRenderError> {
        let geometry = target
            .view_logical_size()
            .map(smithay::utils::Rectangle::from_size)
            .unwrap_or_else(|| output_geometry(self.output.current_location(), self.logical_size));
        render_capture(
            self.graphics.renderer(),
            CaptureRenderContext {
                scene_renderer: &self.scene_renderer,
                view_images: &self.view_images,
                scene: &scene.elements,
                cursor,
                output_geometry: geometry,
                output_transform: self.output.current_transform(),
                clear_color: self.clear_color,
            },
            target,
            buffer,
            damage_tracker,
        )
    }

    pub(crate) fn finish_capture_readback(
        &mut self,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mapping: &GlesMapping,
        range: std::ops::Range<usize>,
    ) -> Result<(), CaptureRenderError> {
        finish_capture_readback(self.graphics.renderer(), target, buffer, mapping, range)
    }

    pub(crate) fn resize(&mut self, size: Size<i32, smithay::utils::Physical>) {
        if size.w <= 0 || size.h <= 0 {
            return;
        }

        let mode = Mode {
            size,
            refresh: REFRESH_MILLIHZ,
        };
        self.output
            .change_current_state(Some(mode), None, None, None);
        self.output.set_preferred(mode);
        if let Some(logical_size) = crate::backend::output_config::logical_output_size(
            (size.w, size.h),
            self.scale,
            self.transform,
        ) {
            self.logical_size = logical_size.into();
        }
        self.presented_secure = false;
    }

    pub(crate) fn render(
        &mut self,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: DisplayMode,
    ) -> Result<NestedRenderStatus, Error> {
        if !self.powered {
            return Ok(NestedRenderStatus::default());
        }
        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let (states, damage, resize_failed, opening_failed, closing_failed) = {
            let (renderer, mut framebuffer) = self
                .graphics
                .bind()
                .context("binding the nested framebuffer")?;
            let output_name = self.output.name();
            let mut elements = self.scene_renderer.scene_elements(
                renderer,
                &self.view_images,
                surfaces,
                cursor,
                SceneOutput {
                    geometry,
                    name: &output_name,
                    scale: self.scale.as_f64(),
                    transform: self.output.current_transform(),
                    clear_color: self.clear_color,
                    target: mode.target(),
                    color: crate::color::description::ColorTarget::Sdr,
                },
            );
            self.scene_renderer
                .add_damage_overlay(&self.output, mode, &mut elements);

            let (states, damage) =
                render_with_blur_fallback(renderer, BlurPass::Display, |renderer, _| {
                    self.damage_tracker
                        .render_output(renderer, &mut framebuffer, 0, &elements, self.clear_color)
                        .map(|result| (result.states, result.damage.cloned()))
                })
                .context("rendering the nested output")?;
            let resize_failed = self.scene_renderer.take_resize_failure();
            let opening_failed = self.scene_renderer.take_opening_failure();
            let closing_failed = self.scene_renderer.take_closing_failure();
            (
                states,
                damage,
                resize_failed,
                opening_failed,
                closing_failed,
            )
        };

        let mut status = NestedRenderStatus {
            resize_failed,
            opening_failed,
            closing_failed,
            animation_resources: self
                .scene_renderer
                .animation_snapshot_stats(&self.view_images),
            ..NestedRenderStatus::default()
        };
        if let Some(damage) = damage {
            let mut feedback =
                take_presentation_feedback(&self.output, surfaces, cursor, geometry, &states);
            self.graphics
                .submit(Some(&damage))
                .context("submitting the nested output")?;
            self.scene_renderer.accept_resize_frame(
                self.graphics.renderer(),
                &self.view_images,
                &self.output.name(),
            );
            self.scene_renderer.accept_opening_frame(
                self.graphics.renderer(),
                &self.view_images,
                &self.output.name(),
            );
            self.presentation_sequence = self.presentation_sequence.wrapping_add(1);
            self.presented_secure = mode == DisplayMode::Secure;
            let presented_at = Clock::<Monotonic>::new().now();
            feedback.presented::<_, Monotonic>(
                presented_at,
                Refresh::fixed(std::time::Duration::from_nanos(
                    1_000_000_000_000_u64 / REFRESH_MILLIHZ as u64,
                )),
                self.presentation_sequence,
                wp_presentation_feedback::Kind::empty(),
            );
            status.submitted = true;
            status.presented_at = Some(presented_at.into());
            status.presentation_sequence = Some(self.presentation_sequence);
            status.states = Some(states);
            trace!(rectangles = damage.len(), "submitted nested output frame");
        } else {
            self.scene_renderer.accept_resize_frame(
                self.graphics.renderer(),
                &self.view_images,
                &self.output.name(),
            );
            self.scene_renderer.accept_opening_frame(
                self.graphics.renderer(),
                &self.view_images,
                &self.output.name(),
            );
            trace!("skipped nested output frame without damage");
        }

        status.secure_presented = mode == DisplayMode::Secure && self.presented_secure;
        Ok(status)
    }
}

#[derive(Default)]
pub(crate) struct NestedRenderStatus {
    pub(crate) submitted: bool,
    pub(crate) secure_presented: bool,
    pub(crate) presented_at: Option<std::time::Duration>,
    pub(crate) presentation_sequence: Option<u64>,
    pub(crate) states: Option<smithay::backend::renderer::element::RenderElementStates>,
    pub(crate) resize_failed: bool,
    pub(crate) opening_failed: bool,
    pub(crate) closing_failed: bool,
    pub(crate) animation_resources: Option<crate::rendering::AnimationSnapshotStats>,
}

fn desired_transform(transform: sweets_config::MonitorTransform) -> Transform {
    crate::backend::output_config::smithay_transform(transform)
}

fn nested_transform(transform: sweets_config::MonitorTransform) -> Transform {
    Transform::Flipped180 + desired_transform(transform)
}

#[derive(Debug)]
pub(crate) struct Error {
    operation: &'static str,
    source: Box<dyn StdError>,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.operation, self.source)
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.source.as_ref())
    }
}

trait ResultContext<T> {
    fn context(self, operation: &'static str) -> Result<T, Error>;
}

impl<T, E> ResultContext<T> for Result<T, E>
where
    E: StdError + 'static,
{
    fn context(self, operation: &'static str) -> Result<T, Error> {
        self.map_err(|source| Error {
            operation,
            source: Box::new(source),
        })
    }
}
