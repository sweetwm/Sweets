use crate::color::description::ColorTarget;
use std::time::{Duration, Instant};

use smithay::backend::{
    allocator::dmabuf::AsDmabuf,
    drm::compositor::{Fallback, PresentationMode, PrimaryPlaneElement},
    renderer::{
        damage::OutputDamageTracker,
        element::{Element, Id, Kind},
        gles::GlesRenderer,
    },
};
use sweets_ipc::{CursorPlane, PrimaryPlane, TearingCapability, TearingFallback};
use tracing::{debug, info};

use super::{
    FrameCompletion, NativeFrame, NativeOutput, OutputRenderResult, OutputRenderState,
    RenderOutcome,
};
use crate::{
    backend::native::{
        error::ScanoutError,
        output::DisplayFrameCapture,
        planes::PlanePolicy,
        profile::{RenderProfileSample, RenderProfiler},
        render::{NativeRenderTarget, TearingObservation},
    },
    capture::{CaptureBuffer, CaptureOutcome, CaptureTarget},
    frame::PlaneAssignment,
    rendering::{
        BlurPass, CaptureRenderContext, CaptureRenderError, CursorSnapshot, DisplayMode,
        SceneOutput, SceneRenderElement, ViewImageCache, capture_display_frame, color::HdrFrame,
        output_geometry, render_capture, render_with_blur_fallback, take_presentation_feedback,
    },
    shell::SceneElement,
};

impl NativeOutput {
    /// Eligibility before scene sampling; submission can still fail later.
    pub(in crate::backend::native) fn render_ready(&self) -> bool {
        self.powered && !self.page_flip.is_pending() && !self.queue_recovery.is_waiting()
    }

    pub(in crate::backend::native) fn tearing_gate(&self) -> Option<TearingFallback> {
        if !self.allow_tearing {
            Some(TearingFallback::Disabled)
        } else if self.tearing_capability != TearingCapability::Supported {
            Some(match self.tearing_capability {
                TearingCapability::Unknown => TearingFallback::CapabilityUnavailable,
                _ => TearingFallback::Unsupported,
            })
        } else if self.compositor.vrr_enabled() {
            Some(TearingFallback::AdaptiveSync)
        } else if self.hdr.is_some() {
            Some(TearingFallback::Hdr)
        } else if self.output.current_transform() != smithay::utils::Transform::Normal {
            Some(TearingFallback::Transform)
        } else if self.compositor.surface().commit_pending() {
            Some(TearingFallback::Transition)
        } else {
            None
        }
    }

    pub(in crate::backend::native) fn bypass_tearing_deadline(&self) -> bool {
        !matches!(
            self.last_tearing_fallback,
            Some(
                TearingFallback::Scene
                    | TearingFallback::HardwareCursor
                    | TearingFallback::Format
                    | TearingFallback::ClientHint
                    | TearingFallback::TestRejected
                    | TearingFallback::CommitRejected
                    | TearingFallback::Latched
                    | TearingFallback::CapabilityUnavailable
                    | TearingFallback::Recovery
                    | TearingFallback::Transition
            )
        )
    }

    pub(in crate::backend::native) fn render_with_queue_recovery(
        &mut self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: DisplayMode,
        target: &NativeRenderTarget,
    ) -> Result<OutputRenderResult, ScanoutError> {
        if self.queue_recovery.is_waiting() {
            self.redraw_pending = true;
            return Ok(OutputRenderResult {
                outcome: RenderOutcome::QueueRetry,
                state: None,
                tearing: None,
                resize_failed: false,
                opening_failed: false,
                closing_failed: false,
                animation_resources: None,
            });
        }
        match self.render(renderer, views, surfaces, cursor, mode, target) {
            Ok(result) => {
                if matches!(
                    result.outcome,
                    RenderOutcome::Queued | RenderOutcome::NoDamage | RenderOutcome::PoweredOff
                ) {
                    self.confirm_queue_progress();
                }
                Ok(result)
            }
            Err(source) if source.is_transient_queue_failure() => {
                self.recover_transient_queue_failure(source)
            }
            Err(source) => Err(source),
        }
    }

    pub(in crate::backend::native) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        surfaces: &[SceneElement],
        cursor: &CursorSnapshot,
        mode: DisplayMode,
        target: &NativeRenderTarget,
    ) -> Result<OutputRenderResult, ScanoutError> {
        if !self.powered {
            return Ok(OutputRenderResult {
                outcome: RenderOutcome::PoweredOff,
                state: None,
                tearing: None,
                resize_failed: false,
                opening_failed: false,
                closing_failed: false,
                animation_resources: None,
            });
        }
        if self.page_flip.is_pending() {
            self.redraw_pending = true;
            return Ok(OutputRenderResult {
                outcome: RenderOutcome::Deferred,
                state: None,
                tearing: None,
                resize_failed: false,
                opening_failed: false,
                closing_failed: false,
                animation_resources: None,
            });
        }

        let swapchain_changed = self.swapchain.apply(
            &mut self.compositor,
            renderer.egl_context().dmabuf_render_formats(),
            &self.name,
            self.allow_tearing,
        );
        if swapchain_changed {
            self.reset_plane_tracking();
        }
        let geometry = output_geometry(self.output.current_location(), self.logical_size());
        let output_name = self.output.name();
        let mut elements = self.scene_renderer.scene_elements(
            renderer,
            views,
            surfaces,
            cursor,
            SceneOutput {
                geometry,
                name: &output_name,
                scale: self.scale.as_f64(),
                transform: self.output.current_transform(),
                clear_color: self.clear_color,
                target: mode.target(),
                color: self
                    .hdr
                    .as_ref()
                    .map_or(ColorTarget::Sdr, |_| ColorTarget::Hdr {
                        sdr_brightness: self.sdr_brightness.nits(),
                    }),
            },
        );
        let resize_failed = self.scene_renderer.take_resize_failure();
        let opening_failed = self.scene_renderer.take_opening_failure();
        let closing_failed = self.scene_renderer.take_closing_failure();
        let animation_resources = self.scene_renderer.animation_snapshot_stats(views);
        let optimized_blur = self.scene_renderer.optimized_blur_stats();
        let (width, height) = self.mode.size();
        let scene = crate::rendering::PrimaryPlaneScene::inspect(
            surfaces,
            &elements,
            &output_name,
            geometry,
            self.scale.as_f64(),
            (i32::from(width), i32::from(height)).into(),
        );
        let policy = PlanePolicy::for_output(
            self.output.current_transform(),
            scene,
            target.fullscreen,
            mode,
            self.render_config,
        )
        .with_hdr(self.hdr.is_some());
        self.log_plane_policy_transition(policy);
        let render_started = Instant::now();
        self.scene_renderer
            .add_damage_overlay(&self.output, mode, &mut elements);
        let (encoded, scene_states) = match self.render_hdr_scene(renderer, &elements)? {
            Some(scene) => {
                let (scanout, states) = scene.into_scanout();
                (Some(scanout), Some(states))
            }
            None => (None, None),
        };
        let scanout = encoded.as_deref().unwrap_or(&elements);
        let mut frame = render_with_blur_fallback(renderer, BlurPass::Display, |renderer, _| {
            self.compositor
                .render_frame(renderer, scanout, self.clear_color, policy.frame_flags())
        })
        .map_err(|source| ScanoutError::Render(Box::new(source)))?;
        let render_time = render_started.elapsed();
        if let Some(mut states) = scene_states {
            // feedback follows the scene and the encoded cursor; KMS diagnostics stay on the final frame
            states
                .states
                .extend(std::mem::take(&mut frame.states.states));
            frame.states = states;
        }
        self.redraw_pending = false;
        let direct_primary = match &frame.primary_element {
            PrimaryPlaneElement::Element(element) => {
                Some((element.id().clone(), element.current_commit()))
            }
            PrimaryPlaneElement::Swapchain(_) => None,
        };
        let primary_scanout = direct_primary.is_some();
        let hardware_cursor = frame.cursor_element.is_some();
        let (client_hint_async, mut fallback) = target.tearing.inspect(
            &elements,
            self.scale.as_f64(),
            (i32::from(width), i32::from(height)).into(),
        );
        fallback = self.tearing_gate().or(fallback);
        if fallback.is_none()
            && ((swapchain_changed && !primary_scanout)
                || mode != DisplayMode::Normal
                || resize_failed
                || opening_failed
                || closing_failed)
        {
            fallback = Some(TearingFallback::Transition);
        }
        if fallback.is_none() && hardware_cursor {
            fallback = Some(TearingFallback::HardwareCursor);
        }
        let mut tearing = TearingObservation {
            candidate: target
                .tearing
                .candidate
                .as_ref()
                .map(|candidate| candidate.window),
            rule: target
                .tearing
                .candidate
                .as_ref()
                .and_then(|candidate| candidate.rule),
            client_hint_async,
            fallback,
            submission: None,
        };
        let software_cursor = !hardware_cursor
            && elements
                .iter()
                .any(|element| element.kind() == Kind::Cursor);
        let display_frame_capture = match &frame.primary_element {
            // an HDR swapchain holds PQ values, which an SDR capture copy cannot use
            PrimaryPlaneElement::Swapchain(primary)
                if self.hdr.is_none()
                    && mode == DisplayMode::Normal
                    && !software_cursor
                    && tearing.fallback.is_some() =>
            {
                primary
                    .buffer()
                    .export()
                    .ok()
                    .map(|buffer| DisplayFrameCapture {
                        needs_capture_composition: surfaces.iter().any(|element| {
                            // Preview sources can disappear and frozen blur can outlive its source.
                            match element {
                                SceneElement::Projected(run) if run.output_name == output_name => {
                                    run.role.is_preview()
                                        || run
                                            .elements
                                            .iter()
                                            .any(|node| matches!(node, SceneElement::CloseFade(_)))
                                }
                                SceneElement::CloseFade(_) => {
                                    element.visible_on_output(&output_name, geometry)
                                }
                                _ => false,
                            }
                        }),
                        buffer,
                        sync: primary.sync.clone(),
                    })
            }
            _ => None,
        };
        let (damage_rectangles, damage_pixels) = diagnostic_damage(&frame, &mut self.profiler);
        let feedback = (!frame.is_empty).then(|| {
            take_presentation_feedback(&self.output, surfaces, cursor, geometry, &frame.states)
        });
        let state = OutputRenderState {
            states: std::mem::take(&mut frame.states),
            dmabuf_feedback: self.dmabuf_feedback.clone(),
        };
        let (sync_waited, sync_time) = wait_for_frame_sync(&frame)?;
        let profile_sample = RenderProfileSample {
            queued: !frame.is_empty,
            no_damage: frame.is_empty,
            direct_primary,
            hardware_cursor,
            sync_waited,
            render_time,
            sync_time,
            damage_rectangles,
            damage_pixels,
            optimized_blur,
        };
        if frame.is_empty {
            if tearing.fallback.is_some() {
                self.observe_tearing_fallback(tearing.fallback);
            }
            self.profiler.record(profile_sample);
            self.display_frame_capture = display_frame_capture;
            self.log_plane_transition(primary_scanout, hardware_cursor);
            self.scene_renderer
                .accept_resize_frame(renderer, views, &output_name);
            self.scene_renderer
                .accept_opening_frame(renderer, views, &output_name);
            return Ok(OutputRenderResult {
                outcome: RenderOutcome::NoDamage,
                state: Some(state),
                tearing: Some(tearing),
                resize_failed,
                opening_failed,
                closing_failed,
                animation_resources,
            });
        }
        drop(frame);

        if let Some(feedback) = feedback {
            let requested = if tearing.fallback.is_none() {
                PresentationMode::Asynchronous
            } else {
                PresentationMode::Synchronized
            };
            let submission = self
                .compositor
                .queue_frame_with_mode(
                    NativeFrame {
                        presentation_feedback: feedback,
                        planes: PlaneAssignment {
                            primary: if primary_scanout {
                                PrimaryPlane::DirectScanout
                            } else {
                                PrimaryPlane::Composited
                            },
                            cursor: if hardware_cursor {
                                Some(CursorPlane::Hardware)
                            } else {
                                software_cursor.then_some(CursorPlane::Software)
                            },
                        },
                    },
                    requested,
                )
                .map_err(|source| ScanoutError::Queue(Box::new(source)))?;
            tearing.submission = Some(submission);
            tearing.fallback = submission
                .fallback
                .map(fallback_reason)
                .or(tearing.fallback);
        }
        self.observe_tearing_fallback(tearing.fallback);
        self.page_flip.queue(mode == DisplayMode::Secure);
        self.profiler.record(profile_sample);
        self.display_frame_capture = display_frame_capture;
        self.log_plane_transition(primary_scanout, hardware_cursor);
        self.scene_renderer
            .accept_resize_frame(renderer, views, &output_name);
        self.scene_renderer
            .accept_opening_frame(renderer, views, &output_name);
        Ok(OutputRenderResult {
            outcome: RenderOutcome::Queued,
            state: Some(state),
            tearing: Some(tearing),
            resize_failed,
            opening_failed,
            closing_failed,
            animation_resources,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "capture uses shared renderer resources and a client-owned destination"
    )]
    pub(in crate::backend::native) fn capture(
        &mut self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        scene: &crate::protocol::CaptureScene,
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut OutputDamageTracker>,
    ) -> Result<CaptureOutcome, CaptureRenderError> {
        // damage-driven requests must reach the stream's tracker in render_capture
        if damage_tracker.is_none()
            && scene.may_reuse_display
            && !self.redraw_pending
            && self.hdr.is_none()
            && let Some(display_frame) = &mut self.display_frame_capture
            && !display_frame.needs_capture_composition
            && let Some(outcome) = capture_display_frame(
                renderer,
                &mut display_frame.buffer,
                &display_frame.sync,
                target,
                buffer,
            )?
        {
            if !self.display_frame_capture_logged {
                info!(
                    output = self.name,
                    "full-output screen capture is reusing the composited display frame"
                );
                self.display_frame_capture_logged = true;
            }
            return Ok(outcome);
        }
        let geometry = target
            .view_logical_size()
            .map(smithay::utils::Rectangle::from_size)
            .unwrap_or_else(|| output_geometry(self.output.current_location(), self.logical_size));
        render_capture(
            renderer,
            CaptureRenderContext {
                scene_renderer: &self.scene_renderer,
                view_images: views,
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

    pub(in crate::backend::native) fn complete_page_flip(
        &mut self,
    ) -> Result<FrameCompletion, ScanoutError> {
        if !self.page_flip.is_pending() {
            return Ok(FrameCompletion {
                frame: None,
                secure: false,
                adaptive_sync: self.compositor.vrr_enabled(),
                submission: None,
                redraw_pending: false,
            });
        }
        let completion = self
            .compositor
            .frame_submitted_with_mode()
            .map_err(|source| ScanoutError::FrameSubmitted(Box::new(source)))?;
        let (frame, submission) = completion.unzip();
        let secure = self.page_flip.complete(frame.is_some());
        Ok(FrameCompletion {
            frame,
            secure,
            adaptive_sync: self.compositor.vrr_enabled(),
            submission,
            redraw_pending: std::mem::take(&mut self.redraw_pending),
        })
    }

    fn observe_tearing_fallback(&mut self, fallback: Option<TearingFallback>) {
        if self.last_tearing_fallback != fallback {
            debug!(
                output = self.name,
                ?fallback,
                "fullscreen tearing eligibility changed"
            );
            self.last_tearing_fallback = fallback;
        }
    }

    fn log_plane_transition(&mut self, primary_scanout: bool, hardware_cursor: bool) {
        if self.last_primary_scanout != Some(primary_scanout)
            || self.last_hardware_cursor != Some(hardware_cursor)
        {
            debug!(
                output = self.name,
                primary = if primary_scanout {
                    "direct-scanout"
                } else {
                    "composited"
                },
                cursor = if hardware_cursor {
                    "hardware"
                } else {
                    "software-or-hidden"
                },
                "DRM plane assignment changed"
            );
        }
        self.last_primary_scanout = Some(primary_scanout);
        self.last_hardware_cursor = Some(hardware_cursor);
    }

    /// renders the scene into the HDR intermediate, returning the element that encodes it
    fn render_hdr_scene(
        &mut self,
        renderer: &mut GlesRenderer,
        elements: &[SceneRenderElement],
    ) -> Result<Option<HdrFrame>, ScanoutError> {
        let Some(hdr) = &mut self.hdr else {
            return Ok(None);
        };
        let space = super::hdr::space(
            self.mode,
            self.scale.as_f64(),
            self.output.current_transform(),
        );
        hdr.render(
            renderer,
            space,
            elements,
            self.clear_color,
            self.sdr_brightness.nits(),
            &self.name,
        )
        .map(Some)
        .map_err(|source| ScanoutError::Hdr(Box::new(source)))
    }

    fn log_plane_policy_transition(&mut self, policy: PlanePolicy) {
        let inputs = policy.inputs();
        if self.last_plane_policy_inputs != Some(inputs) {
            debug!(
                output = self.name,
                fullscreen = inputs.fullscreen,
                single_surface = inputs.single_surface,
                compositor_opacity_opaque = inputs.compositor_opacity_opaque,
                constant_alpha_opaque = inputs.constant_alpha_opaque,
                framebuffer_effect = inputs.has_effect,
                secure_scene = inputs.secure_scene,
                hdr = inputs.hdr,
                cursor_plane = if inputs.secure_scene {
                    "secure-scene-veto"
                } else if inputs.disable_cursor_plane {
                    "disabled-by-config"
                } else {
                    "eligible"
                },
                primary_plane = if inputs.hdr {
                    "hdr-veto"
                } else if inputs.secure_scene {
                    "secure-scene-veto"
                } else if inputs.debug_damage {
                    "debug-damage-veto"
                } else if inputs.disable_direct_scanout {
                    "disabled-by-config"
                } else if policy.primary_enabled() {
                    "eligible"
                } else {
                    "scene-ineligible"
                },
                normal_transform = inputs.normal_transform,
                primary_enabled = policy.primary_enabled(),
                "DRM plane policy changed"
            );
        }
        self.last_plane_policy_inputs = Some(inputs);
    }
}

fn wait_for_frame_sync<B, F, E>(
    frame: &smithay::backend::drm::compositor::RenderFrameResult<'_, B, F, E>,
) -> Result<(bool, Duration), ScanoutError>
where
    B: smithay::backend::allocator::Buffer,
    F: smithay::backend::drm::Framebuffer,
{
    let wait =
        frame.needs_sync() && matches!(frame.primary_element, PrimaryPlaneElement::Swapchain(_));
    if !wait {
        return Ok((false, Duration::ZERO));
    }
    let started = Instant::now();
    if let PrimaryPlaneElement::Swapchain(primary) = &frame.primary_element {
        primary
            .sync
            .wait()
            .map_err(|source| ScanoutError::Sync(Box::new(source)))?;
    }
    Ok((true, started.elapsed()))
}

fn diagnostic_damage<B, F, E>(
    frame: &smithay::backend::drm::compositor::RenderFrameResult<'_, B, F, E>,
    profiler: &mut RenderProfiler,
) -> (usize, u64)
where
    B: smithay::backend::allocator::Buffer,
    F: smithay::backend::drm::Framebuffer,
    E: Element,
{
    if !profiler.enabled() {
        return (0, 0);
    }
    profiler
        .damage_tracker()
        .and_then(|tracker| {
            frame
                .damage_from_age(tracker, 1, std::iter::empty::<Id>())
                .ok()
        })
        .and_then(|(damage, _)| damage.cloned())
        .map(|damage| {
            let pixels = damage
                .iter()
                .map(|rect| {
                    u64::try_from(rect.size.w.max(0)).unwrap_or_default()
                        * u64::try_from(rect.size.h.max(0)).unwrap_or_default()
                })
                .sum();
            (damage.len(), pixels)
        })
        .unwrap_or_default()
}

fn fallback_reason(fallback: Fallback) -> TearingFallback {
    match fallback {
        Fallback::Unsupported => TearingFallback::Unsupported,
        Fallback::CapabilityUnavailable => TearingFallback::CapabilityUnavailable,
        Fallback::Format => TearingFallback::Format,
        Fallback::Transition => TearingFallback::Transition,
        Fallback::Recovery => TearingFallback::Recovery,
        Fallback::Latched => TearingFallback::Latched,
        Fallback::TestRejected => TearingFallback::TestRejected,
        Fallback::CommitRejected => TearingFallback::CommitRejected,
    }
}
