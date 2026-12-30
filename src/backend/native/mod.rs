mod config;
mod connector;
mod device;
mod diagnostics;
pub(crate) use device::RetiredDrmDevice;
mod edid;
mod error;
mod forced_hdr;
mod frame_security;
mod gpu;
mod input;
mod input_device;
mod input_source;
mod output;
mod planes;
mod profile;
mod render;
mod switch;
mod udev;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        session::{Event as SessionEvent, Session, libseat},
        udev::UdevEvent,
    },
    output::Output,
    reexports::input::Libinput,
    utils::{Logical, Size},
};
use tracing::{debug, info, warn};

use crate::{rendering::animation_shader, tracked::Tracked};

use self::{
    connector::ConnectorProbe,
    device::{NativeDrmDevice, RetireReason},
    udev::UdevBackend,
};
pub(crate) use self::{
    device::NativeDrmSource, error::NativeBackendError, render::NativeRenderStatus,
    render::NativeRenderTarget, render::TearingObservation,
};

pub(crate) struct NativeSources {
    pub(crate) session: libseat::LibSeatSessionNotifier,
    pub(crate) udev: UdevBackend,
    pub(crate) input: input_source::NativeInputSource,
    pub(crate) drm: Vec<NativeDrmSource>,
}

pub(crate) enum NativeDrmChange {
    Opened(NativeDrmSource),
    Retired(RetiredDrmDevice),
}

pub(crate) struct NativeBackend {
    devices: HashMap<u64, NativeDrmDevice>,
    input_devices: Tracked<HashMap<String, input_device::NativeInputDevice>>,
    /// devices whose scroll factor is not 1.0, matched by libinput identity
    /// so the axis path neither allocates nor formats a device id
    scaled_devices: Vec<(
        smithay::reexports::input::Device,
        sweets_config::ScrollFactor,
    )>,
    /// switch states of devices libinput removed, restored if they come back
    retained_switches: HashMap<PathBuf, switch::SwitchStates>,
    known_drm_nodes: HashMap<u64, PathBuf>,
    libinput: Libinput,
    input_drain: input_source::InputDrainRequest,
    session: libseat::LibSeatSession,
    background: sweets_config::Background,
    artwork: Option<crate::config::artwork::Artwork>,
    render_config: sweets_config::NativeRenderConfig,
    /// outputs `SWEETS_DEBUG_FORCE_HDR_RENDER` names, fixed for the session
    forced_hdr: Vec<String>,
    started_at: Instant,
    monitor_rules: Vec<sweets_config::MonitorRule>,
    runtime_monitor_rules: Option<Vec<sweets_config::MonitorRule>>,
    recovery_monitor_rules: Option<Vec<sweets_config::MonitorRule>>,
    accepted_render_budgets: HashMap<String, sweets_config::MaxRenderTime>,
    adaptive_sync_transition_failures: HashSet<String>,
    rebuild_retry: config::RebuildRetry,
    gamma_outputs: HashSet<String>,
    retired_gamma_controls: HashSet<String>,
    input_config: sweets_config::InputConfig,
    /// selectors a toggle_input binding has forced, cleared by a reload
    input_overrides: input::InputOverrides,
    power_states: HashMap<String, bool>,
    panel_policy: crate::backend::output_config::PanelPolicy,
    session_access: NativeSessionAccess,
    shutdown_complete: bool,
    /// the installed animation shaders, compiled again for a GPU that appears later
    animation_shaders: sweets_config::AnimationShaders,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeSessionAccess {
    Active,
    Deactivating,
    Paused,
}

impl NativeBackend {
    /// collects pending client-buffer copy completions
    pub(crate) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        self.devices
            .values()
            .flat_map(|device| device.take_retained_copy_fences())
            .collect()
    }

    pub(crate) fn new(
        background: sweets_config::Background,
        artwork: Option<crate::config::artwork::Artwork>,
        monitor_rules: &[sweets_config::MonitorRule],
        input_config: &sweets_config::InputConfig,
        render_config: sweets_config::NativeRenderConfig,
    ) -> Result<(Self, NativeSources), NativeBackendError> {
        let (session, session_notifier) =
            libseat::LibSeatSession::new().map_err(NativeBackendError::Session)?;
        let seat_name = session.seat();
        let udev = UdevBackend::new(&seat_name).map_err(NativeBackendError::Udev)?;
        let known_drm_nodes = udev
            .device_list()
            .map(|(device_id, path)| (device_id, path.to_path_buf()))
            .collect();

        let mut libinput = Libinput::new_with_udev(LibinputSessionInterface::from(session.clone()));
        libinput
            .udev_assign_seat(&seat_name)
            .map_err(|()| NativeBackendError::LibinputSeat)?;
        if !session.is_active() {
            debug!("native session is inactive; starting libinput suspended");
            libinput.suspend();
        }
        let input_drain = input_source::InputDrainRequest::default();
        let input = input_source::NativeInputSource::new(
            LibinputInputBackend::new(libinput.clone()),
            input_drain.clone(),
        );

        let session_access = if session.is_active() {
            NativeSessionAccess::Active
        } else {
            NativeSessionAccess::Paused
        };
        let mut backend = Self {
            devices: HashMap::new(),
            input_devices: Tracked::new(HashMap::new()),
            scaled_devices: Vec::new(),
            retained_switches: HashMap::new(),
            known_drm_nodes,
            libinput,
            input_drain,
            session,
            background,
            artwork,
            render_config,
            forced_hdr: forced_hdr::outputs(),
            started_at: Instant::now(),
            monitor_rules: monitor_rules.to_vec(),
            runtime_monitor_rules: None,
            recovery_monitor_rules: None,
            accepted_render_budgets: HashMap::new(),
            adaptive_sync_transition_failures: HashSet::new(),
            rebuild_retry: config::RebuildRetry::default(),
            gamma_outputs: HashSet::new(),
            retired_gamma_controls: HashSet::new(),
            input_config: input_config.clone(),
            input_overrides: input::InputOverrides::default(),
            power_states: HashMap::new(),
            panel_policy: crate::backend::output_config::PanelPolicy::default(),
            session_access,
            shutdown_complete: false,
            animation_shaders: sweets_config::AnimationShaders::default(),
        };
        if backend.session.is_active() {
            backend
                .drain_queued_input_devices(smithay::input::keyboard::LedState::default())
                .map_err(NativeBackendError::LibinputDispatch)?;
        }
        let drm = if backend.session.is_active() {
            backend.open_missing_drm_devices()
        } else {
            Vec::new()
        };
        if backend.session.is_active()
            && let Err(error) = backend.reconfigure_connected_outputs(true, ConnectorProbe::Force)
        {
            warn!(%error, "failed to apply initial monitor configuration");
        }
        if backend.session.is_active() && !backend.has_outputs() {
            return Err(NativeBackendError::NoUsableOutputs);
        }
        for device in backend.devices.values() {
            device.turn_off_unused_screens();
        }
        let active = backend
            .devices
            .values()
            .flat_map(NativeDrmDevice::outputs)
            .map(output::NativeOutput::name)
            .collect::<Vec<_>>();
        forced_hdr::warn_unmatched(&backend.forced_hdr, &active);
        info!(
            seat = %seat_name,
            active = backend.session.is_active(),
            drm_nodes = backend.known_drm_nodes.len(),
            opened_drm_devices = backend.devices.len(),
            "initialized native session foundation"
        );
        Ok((
            backend,
            NativeSources {
                session: session_notifier,
                udev,
                input,
                drm,
            },
        ))
    }

    pub(crate) fn record_drm_token(&mut self, device_id: u64, token: RegistrationToken) {
        if let Some(device) = self.devices.get_mut(&device_id) {
            device.set_registration(token);
        }
    }

    pub(crate) fn discard_drm_device(&mut self, device_id: u64) {
        let output_names = self
            .devices
            .get(&device_id)
            .map(|device| {
                device
                    .outputs()
                    .map(|output| output.name().to_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.retire_gamma_outputs(&output_names);
        if let Some(device) = self.devices.remove(&device_id) {
            device.retire(&mut self.session, RetireReason::SourceInstallFailed);
        }
        if let Err(error) = self.reconfigure_connected_outputs(true, ConnectorProbe::Cached) {
            warn!(%error, "failed to repair outputs after discarding a DRM device");
        }
    }

    pub(crate) fn handle_session_event(
        &mut self,
        event: SessionEvent,
        leds: smithay::input::keyboard::LedState,
    ) -> Result<Vec<NativeDrmSource>, NativeBackendError> {
        match event {
            SessionEvent::PauseSession => {
                info!("pausing native session devices");
                self.pause_session_devices(NativeSessionAccess::Paused);
                Ok(Vec::new())
            }
            SessionEvent::ActivateSession => {
                info!("resuming native session devices");
                self.libinput
                    .resume()
                    .map_err(|()| NativeBackendError::LibinputResume)?;
                if !self.input_drain.request() {
                    debug!("draining resumed input devices before the first polled input event");
                    self.drain_queued_input_devices(leds)
                        .map_err(NativeBackendError::LibinputDispatch)?;
                }

                self.retire_outputs_to_rebuild();
                for device in self.devices.values_mut() {
                    match device.activate() {
                        Ok(()) => {}
                        Err(error) => {
                            warn!(
                                device_id = device.id(),
                                path = ?device.path(),
                                %error,
                                "failed to reactivate DRM device"
                            );
                            device.retire_outputs();
                        }
                    }
                }
                let sources = self.open_missing_drm_devices();
                match self.reconfigure_connected_outputs(true, ConnectorProbe::Force) {
                    Ok(_) => {}
                    // waiting is safe only when a pause really follows: input stays off until then
                    Err(error)
                        if config::lost_session_access(&error)
                            && self.devices.values().any(NativeDrmDevice::lost_master) =>
                    {
                        info!(
                            %error,
                            "DRM access was revoked during session activation; waiting for the next one"
                        );
                        self.pause_session_devices(NativeSessionAccess::Deactivating);
                        return Ok(sources);
                    }
                    Err(error) => {
                        warn!(%error, "failed to repair outputs after session activation");
                    }
                }
                for device in self.devices.values() {
                    device.turn_off_unused_screens();
                }
                self.session_access = NativeSessionAccess::Active;
                self.restore_all_gamma();
                Ok(sources)
            }
        }
    }

    pub(crate) fn change_vt(&mut self, vt: i32) -> Result<(), libseat::Error> {
        // smithay's libseat notifier disables access before it delivers the
        // pause event. Restore while this explicit switch still owns DRM, and
        // an external deactivation is instead repaired immediately after resume
        self.restore_all_gamma();
        // the console must not inherit PQ signalling; a refused or same-VT
        // switch signals HDR again before the next frame
        for device in self.devices.values_mut() {
            device.release_hdr_signalling();
        }
        self.session.change_vt(vt)
    }

    pub(crate) fn handle_udev_event(&mut self, event: UdevEvent) -> Option<NativeDrmChange> {
        // the kernel takes DRM before the pause event arrives, and a rebuild in between only
        // loses outputs. Activation opens missing devices and probes every connector again
        let owns_drm =
            self.rendering_active() && !self.devices.values().any(NativeDrmDevice::lost_master);
        match event {
            UdevEvent::Added { device_id, path } => {
                self.known_drm_nodes.insert(device_id, path.clone());
                info!(device_id, ?path, "DRM device appeared");
                if !owns_drm {
                    return None;
                }
                let source = self.open_drm_device(device_id, path);
                if let Err(error) = self.reconfigure_connected_outputs(true, ConnectorProbe::Force)
                {
                    warn!(%error, "failed to repair outputs after DRM device addition");
                }
                source.map(NativeDrmChange::Opened)
            }
            UdevEvent::Changed { device_id } => {
                if !owns_drm {
                    debug!(device_id, "deferring DRM change until the next activation");
                } else if self.devices.contains_key(&device_id) {
                    if let Err(error) =
                        self.reconfigure_connected_outputs(true, ConnectorProbe::Force)
                    {
                        warn!(device_id, %error, "failed to refresh changed DRM outputs");
                    }
                } else if let Some(path) = self.known_drm_nodes.get(&device_id).cloned() {
                    let source = self.open_drm_device(device_id, path);
                    if let Err(error) =
                        self.reconfigure_connected_outputs(true, ConnectorProbe::Force)
                    {
                        warn!(device_id, %error, "failed to configure newly opened DRM device");
                    }
                    return source.map(NativeDrmChange::Opened);
                }
                None
            }
            UdevEvent::Removed { device_id } => {
                self.known_drm_nodes.remove(&device_id);
                let output_names = self
                    .devices
                    .get(&device_id)
                    .map(|device| {
                        device
                            .outputs()
                            .map(|output| output.name().to_owned())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                self.retire_gamma_outputs(&output_names);
                let retired = self.devices.remove(&device_id).map(|device| {
                    device.prepare_retirement(self.session.clone(), RetireReason::Removed)
                });
                if retired.is_none() {
                    debug!(device_id, "removed DRM device was not open");
                }
                if owns_drm
                    && let Err(error) =
                        self.reconfigure_connected_outputs(true, ConnectorProbe::Cached)
                {
                    warn!(%error, "failed to repair outputs after DRM device removal");
                }
                retired.map(NativeDrmChange::Retired)
            }
        }
    }

    pub(crate) fn take_removed_registration(
        &mut self,
        device_id: u64,
    ) -> Option<RegistrationToken> {
        self.devices
            .get_mut(&device_id)
            .and_then(NativeDrmDevice::take_registration)
    }

    pub(crate) fn take_drm_registrations(&mut self) -> Vec<(u64, RegistrationToken)> {
        let mut registrations = self
            .devices
            .values_mut()
            .filter_map(|device| {
                device
                    .take_registration()
                    .map(|registration| (device.id(), registration))
            })
            .collect::<Vec<_>>();
        registrations.sort_by_key(|(device_id, _)| *device_id);
        registrations
    }

    pub(crate) fn shutdown(&mut self) {
        let mut retired = Vec::new();
        self.shutdown_deferred(&mut retired);
    }

    pub(crate) fn shutdown_deferred(&mut self, retired: &mut Vec<RetiredDrmDevice>) {
        if self.shutdown_complete {
            debug!("native backend resources are already released");
            return;
        }

        info!("native shutdown phase: restoring gamma tables");
        self.restore_all_gamma();
        info!("native shutdown phase complete: restored gamma tables");

        if self.rendering_active() {
            for device in self.devices.values_mut() {
                device.release_hdr_signalling();
            }
        } else if self
            .devices
            .values()
            .any(NativeDrmDevice::has_hdr_signalling)
        {
            info!("DRM access is already revoked; HDR signalling stays for the next DRM master");
        }

        info!("native shutdown phase: suspending libinput");
        self.libinput.suspend();
        self.session_access = NativeSessionAccess::Paused;
        info!("native shutdown phase complete: suspended libinput");

        info!(
            input_devices = self.input_devices.len(),
            "native shutdown phase: releasing input device state"
        );
        self.scaled_devices.clear();
        self.input_devices.clear();
        info!("native shutdown phase complete: released input device state");

        let mut device_ids = self.devices.keys().copied().collect::<Vec<_>>();
        device_ids.sort_unstable();
        for device_id in device_ids {
            let Some(device) = self.devices.remove(&device_id) else {
                continue;
            };
            retired.push(device.prepare_retirement(self.session.clone(), RetireReason::Shutdown));
        }

        self.shutdown_complete = true;
        info!("native shutdown phase complete: released backend resources");
    }

    pub(crate) fn outputs(&self) -> Vec<(Output, Size<i32, Logical>)> {
        let mut outputs = self
            .devices
            .values()
            .flat_map(NativeDrmDevice::outputs)
            .map(|output| (output.output().clone(), output.logical_size()))
            .collect::<Vec<_>>();
        outputs.sort_by_key(|(output, _)| output.name());
        outputs
    }

    pub(crate) fn output_power_states(&self) -> Vec<(String, bool)> {
        self.devices
            .values()
            .flat_map(NativeDrmDevice::outputs)
            .map(|output| (output.name().to_owned(), output.is_powered()))
            .collect()
    }

    pub(crate) fn retry_session_recovery_outputs(
        &mut self,
        output_names: &[String],
    ) -> Result<Vec<String>, NativeBackendError> {
        if !self.rendering_active() {
            return Ok(Vec::new());
        }
        let mut recovered = Vec::new();
        for device in self.devices.values_mut() {
            recovered.extend(device.retry_session_recovery_outputs(output_names)?);
        }
        recovered.sort();
        Ok(recovered)
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// stays available across VT pause: seats only drop DRM master there, and
    /// syncobj ioctls do not need it
    pub(crate) fn explicit_sync_device(&self) -> Option<(u64, smithay::backend::drm::DrmDeviceFd)> {
        let device_id = self.devices.keys().copied().min()?;
        let device = self.devices.get(&device_id)?;
        Some((device_id, device.syncobj_import_device()))
    }

    fn open_missing_drm_devices(&mut self) -> Vec<NativeDrmSource> {
        let missing = self
            .known_drm_nodes
            .iter()
            .filter(|(device_id, _)| !self.devices.contains_key(device_id))
            .map(|(device_id, path)| (*device_id, path.clone()))
            .collect::<Vec<_>>();
        missing
            .into_iter()
            .filter_map(|(device_id, path)| self.open_drm_device(device_id, path))
            .collect()
    }

    fn open_drm_device(&mut self, device_id: u64, path: PathBuf) -> Option<NativeDrmSource> {
        if self.devices.contains_key(&device_id) {
            debug!(
                device_id,
                ?path,
                "refusing to open a DRM device that is already held"
            );
            return None;
        }
        match NativeDrmDevice::open(
            device_id,
            path.clone(),
            &mut self.session,
            self.background.clone(),
            self.render_config,
            self.forced_hdr.clone(),
        ) {
            Ok((mut device, source)) => {
                device.set_background_artwork(self.artwork.clone());
                let label = device.path().display().to_string();
                let renderer = device.renderer_mut();
                let (compiled, errors) = animation_shader::compile_best_effort(
                    renderer,
                    &self.animation_shaders,
                    &label,
                );
                animation_shader::install(renderer, compiled);
                for error in errors {
                    warn!(%error, "an animation shader falls back to fade on a new GPU");
                }
                self.devices.insert(device_id, device);
                Some(source)
            }
            Err(error) => {
                warn!(
                    device_id,
                    ?path,
                    %error,
                    "failed to inspect DRM device"
                );
                None
            }
        }
    }

    pub(crate) fn has_outputs(&self) -> bool {
        self.devices
            .values()
            .any(|device| device.outputs().next().is_some())
    }

    /// every GPU renderer with a label for logs, in a stable order
    pub(crate) fn for_each_renderer(
        &mut self,
        mut visit: impl FnMut(&mut smithay::backend::renderer::gles::GlesRenderer, &str),
    ) {
        let mut ids = self.devices.keys().copied().collect::<Vec<_>>();
        ids.sort_unstable();
        for id in ids {
            if let Some(device) = self.devices.get_mut(&id) {
                let label = device.path().display().to_string();
                visit(device.renderer_mut(), &label);
            }
        }
    }

    pub(crate) fn set_animation_shaders(&mut self, shaders: &sweets_config::AnimationShaders) {
        self.animation_shaders = shaders.clone();
    }

    pub(crate) fn invalidate_scene_resources(&mut self) {
        for output in self
            .devices
            .values_mut()
            .flat_map(NativeDrmDevice::outputs_mut)
        {
            output.invalidate_scene_resources();
        }
    }

    pub(crate) fn set_output_power(
        &mut self,
        output_name: &str,
        powered: bool,
    ) -> Result<bool, NativeBackendError> {
        let session_active = self.rendering_active();
        let Some(output) = self.devices.values_mut().find_map(|device| {
            device
                .outputs_mut()
                .find(|output| output.name() == output_name)
        }) else {
            return Err(NativeBackendError::UnknownOutput {
                output: output_name.to_owned(),
            });
        };
        let changed = output
            .set_powered(powered, session_active)
            .map_err(|source| NativeBackendError::PowerOutput {
                output: output_name.to_owned(),
                source,
            })?;
        self.power_states.insert(output_name.to_owned(), powered);
        Ok(changed)
    }

    pub(crate) fn set_gamma(
        &mut self,
        output_name: &str,
        ramp: Option<Vec<u16>>,
    ) -> Result<(), crate::backend::BackendGammaError> {
        if !self.rendering_active() {
            return Err(crate::backend::BackendGammaError::Inactive);
        }
        for device in self.devices.values() {
            if device.set_gamma(output_name, ramp.as_deref())? {
                if ramp.is_some() {
                    self.gamma_outputs.insert(output_name.to_owned());
                } else {
                    self.gamma_outputs.remove(output_name);
                }
                return Ok(());
            }
        }
        Err(crate::backend::BackendGammaError::UnknownOutput(
            output_name.to_owned(),
        ))
    }

    pub(crate) fn restore_all_gamma(&mut self) {
        let rendering_active = self.rendering_active();
        let output_names = take_gamma_restore_targets(&mut self.gamma_outputs, rendering_active);
        if !rendering_active && !self.gamma_outputs.is_empty() {
            debug!(
                outputs = self.gamma_outputs.len(),
                "deferring identity gamma restore until native session resume"
            );
        }
        for output_name in output_names {
            let result = self.devices.values().find_map(|device| {
                match device.set_gamma(&output_name, None) {
                    Ok(true) => Some(Ok(())),
                    Ok(false) => None,
                    Err(error) => Some(Err(error)),
                }
            });
            if let Some(Err(error)) = result {
                warn!(output = output_name, %error, "failed to restore identity gamma table");
                self.gamma_outputs.insert(output_name);
            }
        }
    }

    pub(crate) fn take_retired_gamma_controls(&mut self) -> Vec<String> {
        self.retired_gamma_controls.drain().collect()
    }

    fn retire_gamma_outputs(&mut self, output_names: &[String]) {
        for output_name in output_names {
            if self.gamma_outputs.remove(output_name) {
                let result = self.devices.values().find_map(|device| {
                    match device.set_gamma(output_name, None) {
                        Ok(true) => Some(Ok(())),
                        Ok(false) => None,
                        Err(error) => Some(Err(error)),
                    }
                });
                if let Some(Err(error)) = result {
                    warn!(
                        output = output_name,
                        %error,
                        "failed to restore identity gamma table before output removal"
                    );
                }
            }
            self.retired_gamma_controls.insert(output_name.clone());
        }
    }

    pub(crate) fn rendering_active(&self) -> bool {
        self.session_access == NativeSessionAccess::Active && self.session.is_active()
    }

    /// pauses early when another VT already holds DRM and its pause event is still on the way
    pub(crate) fn pause_if_access_lost(&mut self) -> bool {
        let lost = self.devices.values().any(NativeDrmDevice::lost_master);
        if lost {
            self.pause_session_devices(NativeSessionAccess::Deactivating);
        }
        lost
    }

    fn pause_session_devices(&mut self, state: NativeSessionAccess) {
        self.restore_all_gamma();
        self.session_access = state;
        self.libinput.suspend();
        for device in self.devices.values_mut() {
            device.pause();
        }
    }
}

fn take_gamma_restore_targets(
    gamma_outputs: &mut HashSet<String>,
    rendering_active: bool,
) -> Vec<String> {
    if !rendering_active {
        return Vec::new();
    }
    let mut outputs = std::mem::take(gamma_outputs)
        .into_iter()
        .collect::<Vec<_>>();
    outputs.sort();
    outputs
}

impl Drop for NativeBackend {
    fn drop(&mut self) {
        if !self.shutdown_complete {
            warn!(
                drm_devices = self.devices.len(),
                input_devices = self.input_devices.len(),
                "native backend reached Drop without explicit source teardown"
            );
            self.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::take_gamma_restore_targets;

    #[test]
    fn revoked_session_defers_gamma_restore_without_losing_ownership() {
        let mut outputs = HashSet::from(["DP-1".to_owned(), "DP-2".to_owned()]);

        let targets = take_gamma_restore_targets(&mut outputs, false);

        assert!(targets.is_empty());
        assert_eq!(outputs.len(), 2);
        assert!(outputs.contains("DP-1"));
        assert!(outputs.contains("DP-2"));
    }

    #[test]
    fn active_session_drains_gamma_restore_targets_deterministically() {
        let mut outputs = HashSet::from(["DP-2".to_owned(), "DP-1".to_owned()]);

        let targets = take_gamma_restore_targets(&mut outputs, true);

        assert_eq!(targets, ["DP-1", "DP-2"]);
        assert!(outputs.is_empty());
    }
}
