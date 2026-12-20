//! offscreen multi-output backend for automated presentation testing

use crate::color::description::ColorTarget;
use std::{error::Error as StdError, fmt, time::Instant};

use smithay::{
    backend::{
        allocator::{Fourcc, dmabuf::Dmabuf},
        egl::{EGLContext, EGLDevice, EGLDisplay},
        renderer::{
            Bind, ImportDma, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesMapping, GlesRenderer, GlesTexture},
        },
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
    utils::{Clock, Logical, Monotonic, Physical, Size, Transform},
    wayland::{
        dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
        presentation::Refresh,
    },
};
use tracing::{debug, info, trace, warn};

use crate::{
    capture::{
        CaptureBuffer, CaptureDamageTracker, CaptureDmaConfig, CaptureOutcome, CaptureTarget,
    },
    desktop::OutputPlacement,
    rendering::{
        BlurPass, CaptureRenderContext, CaptureRenderError, CursorSnapshot, DisplayMode,
        OutputSceneRenderer, SceneOutput, ViewImageCache,
        color::{HdrComposition, HdrFrame, HdrOutputSpace},
        finish_capture_readback, output_geometry, render_capture, render_with_blur_fallback,
        take_presentation_feedback,
    },
    shell::SceneElement,
};

mod config;
#[cfg(test)]
mod tests;

const REFRESH_MILLIHZ: i32 = 60_000;

/// one configured offscreen output
pub(crate) struct HeadlessOutputSpec {
    pub(crate) name: String,
    pub(crate) size: Size<i32, Physical>,
    pub(crate) scale: sweets_config::MonitorScale,
    pub(crate) internal: bool,
    /// renders through the HDR encoder into a 10-bit target
    pub(crate) hdr: bool,
    pub(crate) identity: crate::backend::output_config::OutputIdentity,
}

struct HeadlessOutput {
    output: Output,
    target: GlesTexture,
    format: Fourcc,
    hdr: Option<HdrComposition>,
    sdr_brightness: sweets_config::SdrBrightness,
    allow_tearing: bool,
    max_render_time: Option<sweets_config::MaxRenderTime>,
    damage_tracker: OutputDamageTracker,
    scene_renderer: OutputSceneRenderer,
    background_override: Option<sweets_config::Background>,
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    logical_size: Size<i32, Logical>,
    physical_size: Size<i32, Physical>,
    presentation_sequence: u64,
    presented_secure: bool,
    powered: bool,
    internal: bool,
    identity: crate::backend::output_config::OutputIdentity,
    enabled: bool,
    runtime_monitor_override: bool,
}

pub(crate) struct HeadlessBackend {
    pub(super) graphics_info: sweets_ipc::GraphicsInfo,
    renderer: GlesRenderer,
    view_images: ViewImageCache,
    outputs: Vec<HeadlessOutput>,
    background: sweets_config::Background,
    started_at: Instant,
    panel_policy: crate::backend::output_config::PanelPolicy,
    panel_outcome: crate::backend::output_config::PanelOutcome,
}

impl HeadlessBackend {
    /// collects pending client-buffer copy completions
    pub(crate) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        self.outputs
            .iter()
            .flat_map(|output| output.scene_renderer.take_retained_copy_fences())
            .collect()
    }

    pub(crate) fn new(
        specs: &[HeadlessOutputSpec],
        background: sweets_config::Background,
        artwork: Option<crate::config::artwork::Artwork>,
    ) -> Result<Self, Error> {
        if specs.is_empty() {
            return Err(Error::new("at least one headless output is required"));
        }
        let device = EGLDevice::enumerate()
            .context("enumerating EGL devices")?
            .next()
            .ok_or_else(|| Error::new("no EGL device is available for the headless backend"))?;
        let display = {
            // sAFETY: the device comes from Smithay's own enumeration and is
            // moved into the display, which owns it for its whole lifetime!
            #[expect(
                unsafe_code,
                reason = "Smithay's headless EGL entry point is unsafe; the invariant is stated above"
            )]
            unsafe {
                EGLDisplay::new(device)
            }
        }
        .context("opening the EGL display")?;
        let context = EGLContext::new(&display).context("creating the EGL context")?;
        let mut renderer = {
            // sAFETY: the context is created here, is never made current on
            // another thread and is owned by the renderer from this point on!
            #[expect(
                unsafe_code,
                reason = "GlesRenderer::new is unsafe; the invariant is stated above"
            )]
            unsafe {
                GlesRenderer::new(context)
            }
        }
        .context("creating the headless renderer")?;

        let mut outputs = Vec::with_capacity(specs.len());
        let mut location = 0;
        for spec in specs {
            let output = build_output(spec, location);
            let logical_size = logical_size(spec.size, spec.scale);
            let format = if spec.hdr {
                Fourcc::Abgr2101010
            } else {
                Fourcc::Abgr8888
            };
            let target = Offscreen::<GlesTexture>::create_buffer(
                &mut renderer,
                format,
                (spec.size.w, spec.size.h).into(),
            )
            .context("allocating the headless output target")?;
            let hdr = spec
                .hdr
                .then(|| {
                    let space = HdrOutputSpace {
                        mode_size: spec.size,
                        scale: spec.scale.as_f64(),
                        transform: Transform::Normal,
                    };
                    HdrComposition::new(&mut renderer, space)
                })
                .transpose()
                .context("initializing headless HDR composition")?;
            if spec.hdr {
                info!(
                    output = %spec.name,
                    format = "ABGR2101010",
                    intermediate = "ABGR16161616F",
                    width = spec.size.w,
                    height = spec.size.h,
                    intermediate_bytes = i64::from(spec.size.w) * i64::from(spec.size.h) * 8,
                    sdr_white = sweets_config::SdrBrightness::default().nits(),
                    "enabled synthetic headless HDR rendering"
                );
            }
            outputs.push(HeadlessOutput {
                damage_tracker: OutputDamageTracker::from_output(&output),
                output,
                target,
                format,
                hdr,
                sdr_brightness: sweets_config::SdrBrightness::default(),
                allow_tearing: false,
                max_render_time: None,
                scene_renderer: OutputSceneRenderer::with_background(&background, artwork.as_ref()),
                background_override: None,
                scale: spec.scale,
                transform: sweets_config::MonitorTransform::default(),
                logical_size,
                physical_size: spec.size,
                presentation_sequence: 0,
                presented_secure: false,
                powered: true,
                internal: spec.internal,
                identity: spec.identity.clone(),
                enabled: true,
                runtime_monitor_override: false,
            });
            location += logical_size.w;
        }
        info!(
            outputs = outputs.len(),
            "initialized the headless test backend"
        );
        Ok(Self {
            graphics_info: crate::backend::diagnostics::collect(&mut renderer, "headless"),
            renderer,
            view_images: ViewImageCache::new(crate::rendering::profile_render()),
            outputs,
            background,
            started_at: Instant::now(),
            panel_policy: crate::backend::output_config::PanelPolicy::default(),
            panel_outcome: crate::backend::output_config::PanelOutcome::default(),
        })
    }

    pub(crate) fn outputs(&self) -> Vec<(Output, Size<i32, Logical>)> {
        self.outputs
            .iter()
            .filter(|output| output.enabled)
            .map(|output| (output.output.clone(), output.logical_size))
            .collect()
    }

    pub(crate) fn connected_for_resolution(
        &self,
    ) -> Vec<crate::backend::output_config::ConnectedOutput> {
        self.outputs
            .iter()
            .map(|output| crate::backend::output_config::ConnectedOutput {
                name: output.output.name(),
                identity: output.identity.clone(),
                internal: output.internal,
                physical_size_mm: (0, 0),
                modes: Vec::new(),
                adaptive_sync_supported: false,
                rgb_range_supported: false,
                hdr_supported: output.hdr.is_some(),
            })
            .collect()
    }

    pub(crate) fn output_power_states(&self) -> Vec<(String, bool)> {
        self.outputs
            .iter()
            .filter(|output| output.enabled)
            .map(|output| (output.output.name(), output.powered))
            .collect()
    }

    /// records what the lid asks of the panels, reporting a change
    pub(crate) fn set_panel_policy(
        &mut self,
        policy: crate::backend::output_config::PanelPolicy,
    ) -> bool {
        let changed = self.panel_policy != policy;
        self.panel_policy = policy;
        changed
    }

    /// applies the recorded lid policy to the output topology
    pub(crate) fn refresh_panel_outputs(&mut self) {
        // a headless output has no monitor rule behind it, so the lid is the
        // only thing that can disable one and an open lid restores every panel
        let mut states = self
            .outputs
            .iter()
            .map(|output| crate::backend::output_config::PanelState {
                internal: output.internal,
                enabled: true,
            })
            .collect::<Vec<_>>();
        self.panel_outcome =
            crate::backend::output_config::apply_panel_policy(self.panel_policy, &mut states);
        for (output, state) in self.outputs.iter_mut().zip(states) {
            output.enabled = state.enabled;
        }
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        self.started_at.elapsed()
    }

    pub(crate) fn set_background(&mut self, background: sweets_config::Background) {
        self.background = background;
        for output in &mut self.outputs {
            output.scene_renderer.set_background(
                output
                    .background_override
                    .as_ref()
                    .unwrap_or(&self.background),
            );
        }
    }

    pub(crate) fn set_background_artwork(
        &mut self,
        artwork: Option<crate::config::artwork::Artwork>,
    ) {
        for output in &mut self.outputs {
            output
                .scene_renderer
                .set_background_artwork(artwork.as_ref());
        }
    }

    pub(crate) fn set_output_power(&mut self, output_name: &str, powered: bool) -> Option<bool> {
        let output = self.output_mut(output_name)?;
        let changed = output.powered != powered;
        output.powered = powered;
        if !powered {
            output.scene_renderer.clear_damage_overlay();
        }
        Some(changed)
    }

    pub(crate) fn renderer_mut(&mut self) -> &mut GlesRenderer {
        &mut self.renderer
    }

    pub(crate) fn invalidate_scene_resources(&mut self) {
        for output in &mut self.outputs {
            output.scene_renderer.release_optimized_blur();
        }
    }

    /// whether the lid kept a panel on because nothing else was left
    pub(crate) fn panels_kept_as_last_output(&self) -> bool {
        self.panel_outcome == crate::backend::output_config::PanelOutcome::KeptAsLastOutput
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        let mut changed = false;
        for placement in placements {
            let location: smithay::utils::Point<i32, Logical> = placement.location().into();
            let Some(output) = self.output_mut(placement.name()) else {
                continue;
            };
            if output.output.current_location() == location {
                continue;
            }
            output
                .output
                .change_current_state(None, None, None, Some(location));
            changed = true;
        }
        changed
    }

    /// applies reference white and retains the ignored render budget, HDR comes from the output suffix
    pub(crate) fn apply_sdr_brightness(&mut self, rules: &[sweets_config::MonitorRule]) {
        for output in &mut self.outputs {
            let identity = sweets_config::MonitorIdentity {
                connector: &output.output.name(),
                make: output.identity.make.as_deref(),
                model: output.identity.model.as_deref(),
                serial: output.identity.serial.as_deref(),
            };
            let rule = sweets_config::applicable_monitor_rule(rules, &identity);
            output.allow_tearing = rule
                .and_then(sweets_config::MonitorRule::allow_tearing)
                .unwrap_or(false);
            output.max_render_time = rule.and_then(sweets_config::MonitorRule::max_render_time);
            output.sdr_brightness = rule
                .and_then(sweets_config::MonitorRule::sdr_brightness)
                .unwrap_or_default();
        }
    }

    pub(crate) fn has_runtime_monitor_override(&self) -> bool {
        self.outputs
            .iter()
            .any(|output| output.runtime_monitor_override)
    }

    pub(crate) fn output_head_snapshots(&self) -> Vec<crate::backend::OutputHeadSnapshot> {
        self.outputs
            .iter()
            .map(|output| {
                let mode = crate::backend::AdvertisedMode {
                    size: (output.physical_size.w, output.physical_size.h),
                    refresh_millihertz: REFRESH_MILLIHZ,
                    preferred: true,
                };
                let location = output.output.current_location();
                crate::backend::OutputHeadSnapshot {
                    name: output.output.name(),
                    description: format!("Sweets - Headless - {}", output.output.name()),
                    make: output
                        .identity
                        .make
                        .clone()
                        .unwrap_or_else(|| "Sweets".to_owned()),
                    model: output
                        .identity
                        .model
                        .clone()
                        .unwrap_or_else(|| "Headless".to_owned()),
                    serial_number: output
                        .identity
                        .serial
                        .clone()
                        .unwrap_or_else(|| "Unknown".to_owned()),
                    physical_size_mm: (0, 0),
                    modes: vec![mode],
                    enabled: output.enabled,
                    powered: output.powered,
                    current_mode: mode,
                    position: (location.x, location.y),
                    scale: output.scale,
                    transform: output.transform,
                    adaptive_sync_supported: false,
                    adaptive_sync_mode: sweets_config::AdaptiveSyncMode::default(),
                    adaptive_sync: false,
                    allow_tearing: output.allow_tearing,
                    tearing_capability: sweets_ipc::TearingCapability::Unsupported,
                    max_render_time: output.max_render_time,
                    rgb_range: sweets_config::RgbRange::Auto,
                    gamma_size: None,
                    hdr_supported: output.hdr.is_some(),
                    hdr: output.hdr.is_some(),
                    hdr_signalling: false,
                    color_volume: output
                        .hdr
                        .is_some()
                        .then_some(crate::color::description::TargetVolume::SYNTHETIC),
                    sdr_brightness: output.sdr_brightness,
                    scanout_format: Some(output.format),
                }
            })
            .collect()
    }

    pub(crate) fn shm_formats(
        &self,
    ) -> Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format> {
        smithay::backend::renderer::ImportMemWl::shm_formats(&self.renderer).collect()
    }

    pub(crate) fn dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        let formats = self.renderer.dmabuf_formats();
        let node = EGLDevice::device_for_display(self.renderer.egl_context().display())
            .ok()?
            .try_get_render_node()
            .ok()
            .flatten()?;
        DmabufFeedbackBuilder::new(node.dev_id(), formats)
            .build()
            .inspect_err(|error| warn!(%error, "failed to build headless dmabuf feedback"))
            .ok()
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        self.renderer
            .import_dmabuf(dmabuf, None)
            .inspect_err(|error| debug!(%error, "rejected a headless dmabuf import"))
            .is_ok()
    }

    pub(crate) fn capture_dma_configs(&mut self) -> Vec<(String, CaptureDmaConfig)> {
        let Some(config) = self.capture_dma_config() else {
            return Vec::new();
        };
        self.outputs
            .iter()
            .map(|output| (output.output.name(), config.clone()))
            .collect()
    }

    fn capture_dma_config(&mut self) -> Option<CaptureDmaConfig> {
        let node = EGLDevice::device_for_display(self.renderer.egl_context().display())
            .ok()?
            .try_get_render_node()
            .ok()
            .flatten()?;
        Some(CaptureDmaConfig {
            node,
            formats: self.renderer.dmabuf_formats(),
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
        let Some(index) = self.index_of(&target.output_name) else {
            return Ok(CaptureOutcome::NoDamage);
        };
        let output = &self.outputs[index];
        let geometry = target
            .view_logical_size()
            .map(smithay::utils::Rectangle::from_size)
            .unwrap_or_else(|| {
                output_geometry(output.output.current_location(), output.logical_size)
            });
        render_capture(
            &mut self.renderer,
            CaptureRenderContext {
                scene_renderer: &output.scene_renderer,
                view_images: &self.view_images,
                scene: &scene.elements,
                cursor,
                output_geometry: geometry,
                output_transform: output.output.current_transform(),
                clear_color: output.scene_renderer.background_clear_color(),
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
        finish_capture_readback(&mut self.renderer, target, buffer, mapping, range)
    }

    /// renders one output into its offscreen target
    pub(crate) fn render(
        &mut self,
        output_name: &str,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: DisplayMode,
    ) -> Result<HeadlessRenderStatus, Error> {
        let Some(index) = self.index_of(output_name) else {
            return Ok(HeadlessRenderStatus::default());
        };
        let output = &mut self.outputs[index];
        if !output.powered || !output.enabled {
            return Ok(HeadlessRenderStatus::default());
        }
        let geometry = output_geometry(output.output.current_location(), output.logical_size);
        let name = output.output.name();
        let mut elements = output.scene_renderer.scene_elements(
            &mut self.renderer,
            &self.view_images,
            surfaces,
            cursor,
            SceneOutput {
                geometry,
                name: &name,
                scale: output.scale.as_f64(),
                transform: output.output.current_transform(),
                clear_color: output.scene_renderer.background_clear_color(),
                target: mode.target(),
                color: output
                    .hdr
                    .as_ref()
                    .map_or(ColorTarget::Sdr, |_| ColorTarget::Hdr {
                        sdr_brightness: output.sdr_brightness.nits(),
                    }),
            },
        );
        if tracing::enabled!(target: "diagnostics::sweets::primary_scene", tracing::Level::DEBUG) {
            crate::rendering::PrimaryPlaneScene::inspect(
                surfaces,
                &elements,
                &name,
                geometry,
                output.scale.as_f64(),
                output.physical_size,
            );
        }
        output
            .scene_renderer
            .add_damage_overlay(&output.output, mode, &mut elements);
        let space = HdrOutputSpace {
            mode_size: output.physical_size,
            scale: output.scale.as_f64(),
            transform: output.output.current_transform(),
        };
        let hdr = output
            .hdr
            .as_mut()
            .map(|hdr| {
                hdr.render(
                    &mut self.renderer,
                    space,
                    &elements,
                    output.scene_renderer.background_clear_color(),
                    output.sdr_brightness.nits(),
                    &name,
                )
            })
            .transpose()
            .context("rendering the headless HDR scene")?;
        let hdr = hdr.map(HdrFrame::into_scanout);
        let mut framebuffer = self
            .renderer
            .bind(&mut output.target)
            .context("binding the headless output target")?;
        let tracker = &mut output.damage_tracker;
        let scanout = hdr.as_ref().map_or(&elements, |(scanout, _)| scanout);
        let clear = output.scene_renderer.background_clear_color();
        let (rendered_states, damage_rectangles) =
            render_with_blur_fallback(&mut self.renderer, BlurPass::Display, |renderer, _| {
                tracker
                    .render_output(renderer, &mut framebuffer, 0, scanout, clear)
                    .map(|result| (result.states, result.damage.map(Vec::len)))
            })
            .context("rendering the headless output")?;
        drop(framebuffer);
        // feedback follows the scene and the encoded cursor drawn above it
        let states = match hdr {
            Some((_, mut states)) => {
                states.states.extend(rendered_states.states);
                states
            }
            None => rendered_states,
        };

        let mut status = HeadlessRenderStatus {
            resize_failed: output.scene_renderer.take_resize_failure(),
            opening_failed: output.scene_renderer.take_opening_failure(),
            closing_failed: output.scene_renderer.take_closing_failure(),
            animation_resources: output
                .scene_renderer
                .animation_snapshot_stats(&self.view_images)
                .unwrap_or_default(),
            ..HeadlessRenderStatus::default()
        };
        output
            .scene_renderer
            .accept_resize_frame(&self.renderer, &self.view_images, &name);
        output
            .scene_renderer
            .accept_opening_frame(&self.renderer, &self.view_images, &name);
        if let Some(damage_rectangles) = damage_rectangles {
            let mut feedback =
                take_presentation_feedback(&output.output, surfaces, cursor, geometry, &states);
            output.presentation_sequence = output.presentation_sequence.wrapping_add(1);
            output.presented_secure = mode == DisplayMode::Secure;
            let presented_at = Clock::<Monotonic>::new().now();
            feedback.presented::<_, Monotonic>(
                presented_at,
                Refresh::fixed(std::time::Duration::from_nanos(
                    1_000_000_000_000_u64 / REFRESH_MILLIHZ as u64,
                )),
                output.presentation_sequence,
                wp_presentation_feedback::Kind::empty(),
            );
            status.submitted = true;
            status.presented_at = Some(presented_at.into());
            status.presentation_sequence = Some(output.presentation_sequence);
            status.states = Some(states);
            trace!(output = %name, rectangles = damage_rectangles, "rendered headless output frame");
        }
        status.secure_presented = mode == DisplayMode::Secure && output.presented_secure;
        Ok(status)
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.outputs
            .iter()
            .position(|output| output.output.name() == name)
    }

    fn output_mut(&mut self, name: &str) -> Option<&mut HeadlessOutput> {
        self.index_of(name).map(|index| &mut self.outputs[index])
    }
}

fn build_output(spec: &HeadlessOutputSpec, location: i32) -> Output {
    let output = Output::new(
        spec.name.clone(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Sweets".to_owned(),
            model: "Headless".to_owned(),
            serial_number: "Unknown".to_owned(),
        },
    );
    let mode = Mode {
        size: spec.size,
        refresh: REFRESH_MILLIHZ,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Fractional(spec.scale.as_f64())),
        Some((location, 0).into()),
    );
    output.set_preferred(mode);
    output
}

fn logical_size(
    physical: Size<i32, Physical>,
    scale: sweets_config::MonitorScale,
) -> Size<i32, Logical> {
    physical.to_f64().to_logical(scale.as_f64()).to_i32_round()
}

#[derive(Default)]
pub(crate) struct HeadlessRenderStatus {
    pub(crate) submitted: bool,
    pub(crate) resize_failed: bool,
    pub(crate) opening_failed: bool,
    pub(crate) closing_failed: bool,
    pub(crate) secure_presented: bool,
    pub(crate) presented_at: Option<std::time::Duration>,
    pub(crate) presentation_sequence: Option<u64>,
    pub(crate) states: Option<smithay::backend::renderer::element::RenderElementStates>,
    pub(crate) animation_resources: crate::rendering::AnimationSnapshotStats,
}

#[derive(Debug)]
pub(crate) struct Error {
    context: String,
    source: Option<Box<dyn StdError>>,
}

impl Error {
    fn new(context: impl Into<String>) -> Self {
        Self {
            context: context.into(),
            source: None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            Some(source) => write!(formatter, "{}: {source}", self.context),
            None => formatter.write_str(&self.context),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source.as_deref()
    }
}

trait Context<T> {
    fn context(self, context: &'static str) -> Result<T, Error>;
}

impl<T, E: StdError + 'static> Context<T> for Result<T, E> {
    fn context(self, context: &'static str) -> Result<T, Error> {
        self.map_err(|error| Error {
            context: context.to_owned(),
            source: Some(Box::new(error)),
        })
    }
}
