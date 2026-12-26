use std::{path::Path, time::Instant};

use calloop::{
    EventLoop, LoopHandle, RegistrationToken,
    timer::{TimeoutAction, Timer},
};
use smithay::backend::{
    drm::{DrmEvent, DrmEventMetadata, DrmEventTime},
    input::InputEvent,
    libinput::LibinputInputBackend,
    session::Event as SessionEvent,
    udev::UdevEvent,
};
use smithay::{
    reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
    utils::Monotonic, wayland::presentation::Refresh,
};
use tracing::{debug, error, info, trace, warn};

use crate::{
    backend::{NativeBackend, NativeDrmChange, NativeDrmSource, NativeSources},
    input,
};

use super::{ResultContext, RuntimeError, State};

pub(super) struct NativeSourceTokens {
    session: Option<RegistrationToken>,
    udev: Option<RegistrationToken>,
    input: Option<RegistrationToken>,
    #[cfg(target_os = "linux")]
    pub(super) power_key_wake: Option<super::power_key::PowerKeyWake>,
}

impl NativeSourceTokens {
    fn new(session: RegistrationToken) -> Self {
        Self {
            session: Some(session),
            udev: None,
            input: None,
            #[cfg(target_os = "linux")]
            power_key_wake: None,
        }
    }

    pub(super) fn remove_data_sources(
        &mut self,
        loop_handle: &LoopHandle<'static, State>,
        backend: &mut NativeBackend,
    ) {
        info!("native shutdown phase: removing libinput event source");
        if let Some(token) = self.input.take() {
            loop_handle.remove(token);
        }
        #[cfg(target_os = "linux")]
        if let Some(wake) = self.power_key_wake.take() {
            loop_handle.remove(wake.token);
        }
        info!("native shutdown phase complete: removed libinput event source");

        info!("native shutdown phase: removing udev event source");
        if let Some(token) = self.udev.take() {
            loop_handle.remove(token);
        }
        info!("native shutdown phase complete: removed udev event source");

        let registrations = backend.take_drm_registrations();
        info!(
            drm_sources = registrations.len(),
            "native shutdown phase: removing DRM event sources"
        );
        for (device_id, token) in registrations {
            info!(device_id, "removing native DRM event source");
            loop_handle.remove(token);
            info!(device_id, "removed native DRM event source");
        }
        info!("native shutdown phase complete: removed DRM event sources");
    }

    pub(super) fn remove_session_source(&mut self, loop_handle: &LoopHandle<'static, State>) {
        info!("native shutdown phase: removing libseat session source");
        if let Some(token) = self.session.take() {
            loop_handle.remove(token);
        }
        info!("native shutdown phase complete: removed libseat session source");
    }
}

pub(super) fn install_sources(
    event_loop: &mut EventLoop<'static, State>,
    backend: &mut NativeBackend,
    sources: NativeSources,
) -> Result<NativeSourceTokens, RuntimeError> {
    let NativeSources {
        session,
        udev,
        input,
        drm,
    } = sources;
    let loop_handle = event_loop.handle();
    let session_loop_handle = loop_handle.clone();
    let session = match loop_handle.insert_source(session, move |event, _, state| {
        state.handle_native_session_event(event, &session_loop_handle);
    }) {
        Ok(token) => token,
        Err(error) => {
            drop(input);
            drop(udev);
            drop(drm);
            backend.shutdown();
            return Err(calloop::Error::from(error))
                .context("registering the native session source");
        }
    };
    let mut tokens = NativeSourceTokens::new(session);

    let udev_loop_handle = loop_handle.clone();
    tokens.udev = match loop_handle.insert_source(udev, move |event, _, state| {
        state.handle_native_udev_event(event, &udev_loop_handle);
    }) {
        Ok(token) => Some(token),
        Err(error) => {
            let error = calloop::Error::from(error);
            drop(input);
            drop(drm);
            backend.shutdown();
            tokens.remove_session_source(&loop_handle);
            return Err(error).context("registering the udev source");
        }
    };

    tokens.input = match loop_handle.insert_source(input, |event, _, state| {
        state.handle_native_input_event(event);
    }) {
        Ok(token) => Some(token),
        Err(error) => {
            let error = calloop::Error::from(error);
            drop(drm);
            tokens.remove_data_sources(&loop_handle, backend);
            backend.shutdown();
            tokens.remove_session_source(&loop_handle);
            return Err(error).context("registering the libinput source");
        }
    };

    let mut drm_sources = drm.into_iter();
    while let Some(source) = drm_sources.next() {
        let device_id = source.device_id;
        match install_drm_source(&loop_handle, source) {
            Ok(token) => backend.record_drm_token(device_id, token),
            Err(error) => {
                drop(drm_sources);
                tokens.remove_data_sources(&loop_handle, backend);
                backend.shutdown();
                tokens.remove_session_source(&loop_handle);
                return Err(error);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        tokens.power_key_wake = super::power_key::install(&loop_handle);
    }
    #[cfg(not(target_os = "linux"))]
    debug!("wake power-key filtering is available on Linux");
    Ok(tokens)
}

impl State {
    fn handle_native_input_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        self.observe_native_input_activity(&event);
        #[cfg(target_os = "linux")]
        if self.suppress_waking_power_key(&event) {
            self.notify_user_activity(input::InputOrigin::Physical);
            return;
        }
        match event {
            event @ (InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }) => {
                if let InputEvent::DeviceRemoved { device } = &event {
                    self.input_state().cancel_binding_hold();
                    input::keyboard_device_removed(self, device);
                    self.pointer_device_removed();
                }
                let leds = self.keyboard_led_state();
                if let Some(backend) = self.backend.native_mut() {
                    backend.handle_input_event(event, leds);
                }
            }
            InputEvent::SwitchToggle { event } => {
                let trigger = self
                    .backend
                    .native_mut()
                    .and_then(|backend| backend.handle_switch_toggle(&event));
                if let Some(trigger) = trigger {
                    self.run_switch_bindings(trigger);
                }
            }
            event => {
                let scroll_factor = match (&event, self.backend.native_mut()) {
                    (InputEvent::PointerAxis { event }, Some(backend)) => {
                        backend.scroll_factor(event)
                    }
                    _ => sweets_config::ScrollFactor::DEFAULT,
                };
                if let Some(action) = input::handle_native_event(self, event, scroll_factor) {
                    self.queue_action(action);
                }
                self.sync_native_keyboard_leds();
            }
        }
    }

    fn sync_native_keyboard_leds(&mut self) {
        if let Some(leds) = self.take_pending_keyboard_leds() {
            self.backend.update_keyboard_leds(leds);
        }
    }

    fn handle_native_session_event(
        &mut self,
        event: SessionEvent,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        let activated = matches!(event, SessionEvent::ActivateSession);
        if !activated {
            self.hide_scratchpads();
            self.input_state().cancel_binding_hold();
            self.ipc.pause_input_activity();
            self.cancel_native_queue_retry(loop_handle);
            self.cancel_native_recovery(loop_handle);
            self.suspend_native_session_policy();
        }
        let leds = self.keyboard_led_state();
        let sources = match self
            .backend
            .native_mut()
            .map(|backend| backend.handle_session_event(event, leds))
        {
            Some(Ok(sources)) => sources,
            Some(Err(error)) => {
                error!(%error, "failed to update native session devices");
                self.fatal_error = Some(RuntimeError::with_source(
                    "updating native session devices",
                    error,
                ));
                return;
            }
            None => return,
        };
        for source in sources {
            self.install_dynamic_drm_source(loop_handle, source);
        }
        self.sync_backend_outputs();
        // a further VT switch can take DRM back before activation finishes
        if !activated || !self.backend.rendering_active() {
            // output synchronization still snapshots the retained scanout
            // objects while paused. Withdraw gamma availability afterwards so
            // clients cannot reacquire controls until activation completes.
            self.suspend_gamma_controls();
            self.set_all_output_frames_active(false);
            self.release_all_timing();
            return;
        }
        self.backend.update_keyboard_leds(leds);
        self.resume_capture();
        self.seed_hot_corners();
        self.resume_native_input_method();
        self.resume_native_pointer_interactions();
        self.capture_engine.invalidate();
        if matches!(&self.backend, crate::backend::Backend::Native(backend) if !backend.has_outputs())
        {
            self.cancel_native_recovery(loop_handle);
            self.native_recovery.wait_for_output();
            info!("native session resumed without outputs; waiting for a usable output");
            return;
        }
        self.render_native_resume_outputs(loop_handle);
    }

    pub(super) fn render_native_resume_outputs(
        &mut self,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        // output synchronization requests a normal deferred redraw. Consume it
        // here because reset_state requires the first post-resume render to
        // queue a real frame before the VT can be considered recovered.
        let _ = self.take_redraw_requested();
        let recovery_outputs = self
            .backend
            .output_power_states()
            .into_iter()
            .filter_map(|(name, powered)| powered.then_some(name))
            .collect();
        let recovery_generation = self.begin_native_recovery(recovery_outputs, loop_handle);
        let status = match self.render_native_outputs_with_queue_recovery(None, loop_handle) {
            Ok(status) => status,
            Err(error) => {
                error!(%error, "native redraw after session resume failed");
                self.fatal_error = Some(error);
                return;
            }
        };
        if self.native_recovery.waiting_to_retry_modeset() {
            return;
        }
        if status.session_deactivated {
            self.cancel_native_recovery(loop_handle);
            return;
        }
        if status.no_damage_count != 0
            || status.queued_count
                + status.deferred_count
                + status.queue_retry_count
                + status.powered_off_count
                != status.output_count
        {
            error!(
                outputs = status.output_count,
                queued = status.queued_count,
                deferred = status.deferred_count,
                queue_retries = status.queue_retry_count,
                no_damage = status.no_damage_count,
                powered_off = status.powered_off_count,
                "native session resume did not schedule every output"
            );
            self.fatal_error = Some(RuntimeError::message(
                "native session resume did not schedule every output",
            ));
            return;
        }
        info!(
            outputs = status.output_count,
            queued = status.queued_count,
            deferred = status.deferred_count,
            queue_retries = status.queue_retry_count,
            powered_off = status.powered_off_count,
            "scheduled native recovery frames after session resume"
        );
        if let Some(generation) = recovery_generation {
            self.arm_native_recovery(generation, loop_handle);
        }
    }

    fn handle_native_udev_event(
        &mut self,
        event: UdevEvent,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        if let UdevEvent::Removed { device_id } = &event
            && let Some(token) = self
                .backend
                .native_mut()
                .and_then(|backend| backend.take_removed_registration(*device_id))
        {
            loop_handle.remove(token);
        }

        log_udev_event(&event);
        let change = match self.backend.native_mut() {
            Some(backend) => backend.handle_udev_event(event),
            None => return,
        };
        let retired = match change {
            Some(NativeDrmChange::Opened(source)) => {
                self.install_dynamic_drm_source(loop_handle, source);
                None
            }
            Some(NativeDrmChange::Retired(device)) => Some(device),
            None => None,
        };
        self.sync_backend_outputs();
        // output sync releases the protocol's strong import FD before the broker close
        drop(retired);
    }

    /// rebuilds the outputs again after DRM refused a new output's first frame
    pub(super) fn retry_refused_output(&mut self) {
        let Some(backend) = self
            .backend
            .native_mut()
            .filter(|backend| backend.rendering_active())
        else {
            debug!("dropped an output retry while the session is paused");
            return;
        };
        match backend.refresh_outputs() {
            Ok(false) => return,
            Ok(true) => info!("rebuilt outputs after a refused first frame"),
            Err(error) => warn!(%error, "retrying a refused output failed"),
        }
        self.sync_backend_outputs();
    }

    fn install_dynamic_drm_source(
        &mut self,
        loop_handle: &LoopHandle<'static, State>,
        source: NativeDrmSource,
    ) {
        let device_id = source.device_id;
        match install_drm_source(loop_handle, source) {
            Ok(token) => {
                if let Some(backend) = self.backend.native_mut() {
                    backend.record_drm_token(device_id, token);
                }
            }
            Err(error) => {
                if let Some(backend) = self.backend.native_mut() {
                    backend.discard_drm_device(device_id);
                }
                warn!(device_id, %error, "failed to monitor DRM device");
            }
        }
    }

    /// installs the backend's current output topology across the compositor
    pub(crate) fn sync_backend_outputs(&mut self) {
        let config = self.active_config.current().clone();
        match self
            .backend
            .resolve_output_placements(config.monitor_rules())
        {
            Ok(placements) => {
                self.backend.apply_output_placements(&placements);
            }
            Err(error) => {
                warn!(
                    %error,
                    "active monitor rules are invalid for the connected outputs; using deterministic automatic placement"
                );
            }
        }
        // a connector that just appeared may be the one a description rule names
        let resolved = self.backend.resolve_monitor_rules(config.monitor_rules());
        self.backend
            .log_policy_selector_resolutions(config.workspace_rules(), config.window_rules());
        self.replace_output_overrides(&resolved);
        let outputs = self.backend.outputs();
        self.set_monitor_identities(self.backend.connected_for_resolution());
        let display = self.display_handle.clone();
        let power_states = self.backend.output_power_states();
        let dma_configs = self.backend.capture_dma_configs();
        self.sync_outputs(&display, outputs);
        self.sync_output_power_modes(&power_states);
        self.capture_engine.invalidate();
        self.update_capture_dma_configs(dma_configs);
        let explicit_sync_device = self.backend.explicit_sync_device();
        self.sync_explicit_sync_device(explicit_sync_device);
        self.sync_output_administration();
        if let Some(feedback) = self
            .backend
            .native_mut()
            .and_then(|backend| backend.dmabuf_feedback())
        {
            self.update_dmabuf_feedback(&feedback);
        }
    }

    fn handle_native_drm_event(
        &mut self,
        device_id: u64,
        event: &DrmEvent,
        metadata: Option<&DrmEventMetadata>,
        loop_handle: &LoopHandle<'static, State>,
    ) {
        let DrmEvent::VBlank(crtc) = event else {
            return;
        };
        let completion = match self
            .backend
            .native_mut()
            .map(|backend| backend.complete_page_flip(device_id, *crtc))
        {
            Some(Ok(completion)) => completion,
            Some(Err(error)) => {
                error!(device_id, %error, "failed to complete native page flip");
                self.fatal_error = Some(RuntimeError::with_source(
                    "completing a native page flip",
                    error,
                ));
                return;
            }
            None => return,
        };
        if self
            .backend
            .native_mut()
            .is_some_and(|backend| !backend.rendering_active())
        {
            self.cancel_native_queue_retry(loop_handle);
            self.cancel_native_recovery(loop_handle);
            self.suspend_native_session_policy();
        }
        let Some((output, completion)) = completion else {
            return;
        };

        let async_flip = completion.submission.is_some_and(|submission| {
            submission.accepted == smithay::backend::drm::compositor::PresentationMode::Asynchronous
        });
        // On async completion the driver can report the previous vblank. Use
        // dispatch time as a software estimate and leave the refresh phase alone
        let known_time =
            metadata
                .filter(|_| !async_flip)
                .and_then(|metadata| match metadata.time {
                    DrmEventTime::Monotonic(time) if !time.is_zero() => Some(time),
                    DrmEventTime::Monotonic(_) | DrmEventTime::Realtime(_) => None,
                });
        let time = known_time.unwrap_or_else(crate::frame::monotonic_now);
        if let Some(frame) = &completion.frame {
            self.output_frame_presented(
                &output,
                time,
                metadata.map(|metadata| metadata.sequence as u64),
                Some(frame.planes),
                async_flip,
            );
            if !async_flip {
                self.confirm_native_recovery_presentation(&output.name(), loop_handle);
            }
        }
        if completion.secure {
            self.session_lock_output_presented(&output);
        }
        if let Some(mut frame) = completion.frame {
            let refresh =
                output
                    .current_mode()
                    .filter(|_| !async_flip)
                    .map_or(Refresh::Unknown, |mode| {
                        let interval = std::time::Duration::from_nanos(
                            1_000_000_000_000_u64 / mode.refresh.max(1) as u64,
                        );
                        if completion.adaptive_sync {
                            Refresh::Variable(interval)
                        } else {
                            Refresh::fixed(interval)
                        }
                    });
            let sequence = metadata
                .filter(|_| !async_flip)
                .map_or(0, |metadata| metadata.sequence as u64);
            let mut flags = wp_presentation_feedback::Kind::HwCompletion;
            if !async_flip {
                flags.insert(wp_presentation_feedback::Kind::Vsync);
            }
            if known_time.is_some() {
                flags.insert(wp_presentation_feedback::Kind::HwClock);
            }
            frame
                .presentation_feedback
                .presented::<_, Monotonic>(time, refresh, sequence, flags);
        }
        // the vblank path is the compositor's ordinary steady-state redraw, so it observes the same
        // mid-swap hold as the request funnel: a released round whose last commits are still queued
        // behind their acquire points has no coherent frame to draw.
        if completion.redraw_pending {
            if self.presentation_swap_is_incomplete() {
                // keep the request rather than the frame: it is answered by the
                // ordinary funnel as soon as the round hands off.
                self.request_redraw();
            } else if let Err(error) =
                self.render_native_outputs_with_queue_recovery(Some(&output), loop_handle)
            {
                error!(%error, "native redraw after page flip failed");
                self.fatal_error = Some(error);
            }
        }
    }

    pub(super) fn render_native_outputs_with_queue_recovery(
        &mut self,
        only_output: Option<&smithay::output::Output>,
        loop_handle: &LoopHandle<'static, State>,
    ) -> Result<crate::backend::NativeRenderStatus, RuntimeError> {
        // Client damage and unrelated vblanks can arrive before recovery runs.
        // Let the recovery deadline own the next submission after rejection.
        if self.native_recovery.waiting_to_retry_modeset() {
            return Ok(crate::backend::NativeRenderStatus::default());
        }
        let status = match self.render_native_outputs(only_output) {
            Ok(status) => status,
            Err(error) => {
                let Some((output, generation)) = error
                    .source
                    .downcast_ref::<crate::backend::NativeBackendError>()
                    .and_then(crate::backend::NativeBackendError::rejected_modeset_output)
                    .and_then(|output| {
                        self.native_recovery
                            .defer_rejected_modeset(output)
                            .map(|generation| (output, generation))
                    })
                else {
                    return Err(error);
                };
                warn!(output, %error, "first native modeset after resume rejected; waiting to retry with fresh DRM state");
                self.arm_native_recovery(generation, loop_handle);
                return Ok(crate::backend::NativeRenderStatus::default());
            }
        };
        self.update_native_queue_retry(loop_handle)?;
        Ok(status)
    }

    fn update_native_queue_retry(
        &mut self,
        loop_handle: &LoopHandle<'static, State>,
    ) -> Result<(), RuntimeError> {
        // scoped render's receipt cannot cancel another output's retry. The
        // output recovery state remains the authority across partial batches
        let deadline = self
            .backend
            .native_mut()
            .filter(|backend| backend.rendering_active())
            .and_then(|backend| backend.next_queue_retry_deadline());
        let Some(deadline) = deadline else {
            self.cancel_native_queue_retry(loop_handle);
            return Ok(());
        };
        if self
            .native_queue_retry_timer
            .is_some_and(|(_, armed)| armed == deadline)
        {
            return Ok(());
        }
        self.cancel_native_queue_retry(loop_handle);
        let timer_loop_handle = loop_handle.clone();
        let token = loop_handle
            .insert_source(Timer::from_deadline(deadline), move |_, _, state| {
                state.native_queue_retry_timer = None;
                if !state.backend.rendering_active() {
                    return TimeoutAction::Drop;
                }
                let due = state
                    .backend
                    .native_mut()
                    .is_some_and(|backend| backend.permit_due_queue_retries(Instant::now()));
                let result = if due {
                    state
                        .render_native_outputs_with_queue_recovery(None, &timer_loop_handle)
                        .map(|_| ())
                } else {
                    state.update_native_queue_retry(&timer_loop_handle)
                };
                if let Err(error) = result {
                    error!(%error, "native redraw during page-flip queue recovery failed");
                    state.fatal_error = Some(error);
                }
                TimeoutAction::Drop
            })
            .map_err(calloop::Error::from)
            .context("registering native page-flip queue retry")?;
        self.native_queue_retry_timer = Some((token, deadline));
        trace!(
            delay_us = deadline
                .saturating_duration_since(Instant::now())
                .as_micros(),
            "scheduled native page-flip queue retry"
        );
        Ok(())
    }

    pub(super) fn cancel_native_queue_retry(&mut self, loop_handle: &LoopHandle<'static, State>) {
        if let Some((token, _)) = self.native_queue_retry_timer.take() {
            loop_handle.remove(token);
        }
    }
}

fn install_drm_source(
    loop_handle: &LoopHandle<'static, State>,
    source: NativeDrmSource,
) -> Result<RegistrationToken, RuntimeError> {
    let device_id = source.device_id;
    let path = source.path;
    let drm_loop_handle = loop_handle.clone();
    loop_handle
        .insert_source(source.notifier, move |event, metadata, state| {
            log_drm_event(&path, &event, metadata.as_ref());
            state.handle_native_drm_event(device_id, &event, metadata.as_ref(), &drm_loop_handle);
        })
        .map_err(calloop::Error::from)
        .context("registering a DRM device source")
}

fn log_udev_event(event: &UdevEvent) {
    match event {
        UdevEvent::Added { device_id, path } => {
            info!(device_id, ?path, "received DRM add event");
        }
        UdevEvent::Changed { device_id } => {
            debug!(device_id, "received DRM change event");
        }
        UdevEvent::Removed { device_id } => {
            info!(device_id, "received DRM remove event");
        }
    }
}

fn log_drm_event(path: &Path, event: &DrmEvent, metadata: Option<&DrmEventMetadata>) {
    match event {
        DrmEvent::VBlank(crtc) => {
            trace!(?path, ?crtc, ?metadata, "received DRM vblank event");
        }
        DrmEvent::Error(error) => {
            warn!(?path, %error, "DRM event source reported an error");
        }
    }
}
