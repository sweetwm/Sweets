//! offscreen multi-output backend for automated presentation testing.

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
    capture::{CaptureBuffer, CaptureDmaConfig, CaptureOutcome, CaptureTarget},
    desktop::{OutputPlacement, OutputPlacementInput},
    rendering::{
        CaptureRenderContext, CaptureRenderError, CursorSnapshot, OutputSceneRenderer,
        RenderTarget, SceneOutput, ViewImageCache, finish_capture_readback, output_geometry,
        render_capture, take_presentation_feedback,
    },
    shell::SceneElement,
};

const REFRESH_MILLIHZ: i32 = 60_000;

/// one configured offscreen output.
pub(crate) struct HeadlessOutputSpec {
    pub(crate) name: String,
    pub(crate) size: Size<i32, Physical>,
    pub(crate) scale: sweets_config::MonitorScale,
    pub(crate) internal: bool,
    pub(crate) hdr: bool,
    pub(crate) identity: crate::backend::output_config::OutputIdentity,
}

struct HeadlessOutput {
    output: Output,
    target: GlesTexture,
    hdr: Option<crate::rendering::color::HdrComposition>,
    hdr_capability: Option<crate::color::HdrCapability>,
    sdr_brightness: sweets_config::SdrBrightness,
    damage_tracker: OutputDamageTracker,
    scene_renderer: OutputSceneRenderer,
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
    renderer: GlesRenderer,
    view_images: ViewImageCache,
    outputs: Vec<HeadlessOutput>,
    clear_color: [f32; 4],
    started_at: Instant,
    panel_policy: crate::backend::output_config::PanelPolicy,
    panel_outcome: crate::backend::output_config::PanelOutcome,
}

impl HeadlessBackend {
    pub(crate) fn apply_monitor_rules(&mut self, rules: &[sweets_config::MonitorRule]) -> bool {
        let connected = self.connected_for_resolution();
        let mut changed = false;
        for output in &mut self.outputs {
            let Some(identity) = connected
                .iter()
                .find(|item| item.name == output.output.name())
            else {
                continue;
            };
            let brightness =
                sweets_config::applicable_monitor_rule(rules, &identity.monitor_identity())
                    .and_then(sweets_config::MonitorRule::sdr_brightness)
                    .unwrap_or_default();
            changed |= output.sdr_brightness != brightness;
            output.sdr_brightness = brightness;
        }
        changed
    }

    pub(crate) fn new(specs: &[HeadlessOutputSpec], clear_color: [f32; 4]) -> Result<Self, Error> {
        if specs.is_empty() {
            return Err(Error::new("at least one headless output is required"));
        }
        let device = EGLDevice::enumerate()
            .context("enumerating EGL devices")?
            .next()
            .ok_or_else(|| Error::new("no EGL device is available for the headless backend"))?;
        let display = {
            // sAFETY: the device comes from Smithay's own enumeration and is
            // moved into the display, which owns it for its whole lifetime.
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
            // another thread, and is owned by the renderer from this point on.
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
            let target = Offscreen::<GlesTexture>::create_buffer(
                &mut renderer,
                if spec.hdr {
                    Fourcc::Abgr2101010
                } else {
                    Fourcc::Abgr8888
                },
                (spec.size.w, spec.size.h).into(),
            )
            .context("allocating the headless output target")?;
            let hdr = spec
                .hdr
                .then(|| {
                    crate::rendering::color::HdrComposition::new(
                        &mut renderer,
                        crate::rendering::color::HdrOutputSpace {
                            mode_size: spec.size,
                            scale: spec.scale.as_f64(),
                            transform: Transform::Normal,
                        },
                    )
                })
                .transpose()
                .context("initializing headless HDR composition")?;
            if spec.hdr {
                info!(output = %spec.name, format = "Abgr2101010", intermediate = "Abgr16161616f",
                    width = spec.size.w, height = spec.size.h, sdr_white = crate::color::SDR_WHITE,
                    "enabled synthetic headless HDR rendering");
            }
            outputs.push(HeadlessOutput {
                damage_tracker: OutputDamageTracker::from_output(&output),
                output,
                target,
                hdr,
                hdr_capability: spec.hdr.then(crate::color::HdrCapability::synthetic),
                sdr_brightness: sweets_config::SdrBrightness::default(),
                scene_renderer: OutputSceneRenderer::new(),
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
            renderer,
            view_images: ViewImageCache::new(crate::rendering::profile_render()),
            outputs,
            clear_color,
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
                hdr_supported: false,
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

    pub(crate) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
    }

    pub(crate) fn set_output_power(&mut self, output_name: &str, powered: bool) -> Option<bool> {
        let output = self.output_mut(output_name)?;
        let changed = output.powered != powered;
        output.powered = powered;
        Some(changed)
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

    pub(crate) fn placement_inputs(&self) -> Vec<OutputPlacementInput> {
        self.outputs
            .iter()
            .filter(|output| output.enabled)
            .map(|output| {
                OutputPlacementInput::new(
                    output.output.name(),
                    (output.logical_size.w, output.logical_size.h),
                )
            })
            .collect()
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
                    rgb_range: sweets_config::RgbRange::Auto,
                    hdr: output.hdr.is_some(),
                    hdr_requested: output.hdr.is_some(),
                    sdr_brightness: output.sdr_brightness,
                    hdr_supported: output.hdr_capability.is_some(),
                    gamma_size: None,
                }
            })
            .collect()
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
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut OutputDamageTracker>,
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
                scene,
                cursor,
                output_geometry: geometry,
                output_transform: output.output.current_transform(),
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
    ) -> Result<(), CaptureRenderError> {
        finish_capture_readback(&mut self.renderer, target, buffer, mapping)
    }

    /// renders one output into its offscreen target.
    pub(crate) fn render(
        &mut self,
        output_name: &str,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        secure_scene: bool,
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
                clear_color: self.clear_color,
                target: RenderTarget::Display,
            },
        );
        let hdr_frame = output
            .hdr
            .as_mut()
            .map(|hdr| {
                hdr.render_scene(
                    &mut self.renderer,
                    crate::rendering::color::HdrOutputSpace {
                        mode_size: output.physical_size,
                        scale: output.scale.as_f64(),
                        transform: output.output.current_transform(),
                    },
                    std::mem::take(&mut elements),
                    self.clear_color,
                    output.sdr_brightness.value(),
                )
            })
            .transpose()
            .context("rendering headless HDR composition")?;
        let mut framebuffer = self
            .renderer
            .bind(&mut output.target)
            .context("binding the headless output target")?;
        let result = if let Some(hdr) = &hdr_frame {
            output.damage_tracker.render_output(
                &mut self.renderer,
                &mut framebuffer,
                0,
                std::slice::from_ref(&hdr.element),
                self.clear_color,
            )
        } else {
            output.damage_tracker.render_output(
                &mut self.renderer,
                &mut framebuffer,
                0,
                &elements,
                self.clear_color,
            )
        }
        .context("rendering the headless output")?;
        drop(framebuffer);
        let states = if let Some(hdr) = hdr_frame {
            // Headless submits synchronously; retain client buffers until their scene reads finish.
            hdr.sync
                .wait()
                .context("finishing headless HDR scene reads")?;
            if let Some(composition) = &mut output.hdr {
                composition.release_scene_reads();
            }
            hdr.states
        } else {
            result.states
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
        if let Some(damage) = result.damage {
            let mut feedback =
                take_presentation_feedback(&output.output, surfaces, cursor, geometry, &states);
            output.presentation_sequence = output.presentation_sequence.wrapping_add(1);
            output.presented_secure = secure_scene;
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
            trace!(output = %name, rectangles = damage.len(), "rendered headless output frame");
        }
        status.secure_presented = secure_scene && output.presented_secure;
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

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::{ExportMem, TextureMapping};
    use smithay::utils::Rectangle;
    #[test]
    fn hdr_monitor_reference_white_reaches_encoded_pixels_after_reload() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless unavailable; HDR config raster skipped");
            return;
        };
        drop(renderer);
        let spec = HeadlessOutputSpec {
            name: "HDR".to_owned(),
            size: (4, 4).into(),
            scale: Default::default(),
            internal: false,
            hdr: true,
            identity: Default::default(),
        };
        let mut backend = HeadlessBackend::new(&[spec], [1.0; 4]).expect("headless HDR");
        let cursor = CursorSnapshot {
            location: (0.0, 0.0).into(),
            image: smithay::input::pointer::CursorImageStatus::Hidden,
            theme: crate::cursor::CursorThemeSnapshot::empty(),
            dnd_icon: None,
        };
        for (selector, white) in [("*", 50), ("HDR", 400), ("HDR", 1000)] {
            let text =
                format!("sweets.monitor(\"{selector}\", {{hdr=false, sdr_brightness={white}}})");
            let config = sweets_config::load_source("hdr.lua", text.as_bytes()).expect("config");
            assert!(backend.apply_monitor_rules(config.monitor_rules()));
            assert!(!backend.apply_monitor_rules(config.monitor_rules()));
            backend
                .render("HDR", &[], &cursor, false)
                .expect("HDR frame");
            let framebuffer = backend
                .renderer
                .bind(&mut backend.outputs[0].target)
                .expect("read target");
            let mapping = backend
                .renderer
                .copy_framebuffer(
                    &framebuffer,
                    Rectangle::from_size((4, 4).into()),
                    Fourcc::Abgr2101010,
                )
                .expect("10-bit readback");
            let format = mapping.format();
            let bytes = backend
                .renderer
                .map_texture(&mapping)
                .expect("map")
                .to_vec();
            drop(framebuffer);
            assert_eq!(format, Fourcc::Abgr2101010);
            let expected = (crate::color::pq::encode(f64::from(white)) * 1023.0).round() as u32;
            for pixel in bytes.chunks_exact(4) {
                let pixel = u32::from_ne_bytes(pixel.try_into().expect("pixel"));
                for shift in [0, 10, 20] {
                    assert!(((pixel >> shift) & 1023).abs_diff(expected) <= 1);
                }
            }
            assert!(backend.outputs[0].hdr.is_some());
        }
        eprintln!(
            "HDR config raster executed: fallback/startup and connector/reload reference whites"
        );
    }
}
