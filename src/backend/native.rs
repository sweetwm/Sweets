mod connector;
mod device;
mod error;
mod gpu;
mod input;
mod output;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        session::{Event as SessionEvent, Session, libseat},
        udev::{UdevBackend, UdevEvent},
    },
    output::Output,
    reexports::drm::control::crtc,
    reexports::input::Libinput,
    utils::{Logical, Size},
};
use tracing::{debug, info, trace, warn};

use self::{
    device::NativeDrmDevice,
    output::{FrameCompletion, RenderOutcome},
};
pub(crate) use self::{device::NativeDrmSource, error::NativeBackendError};
use crate::{
    desktop::{OutputPlacement, OutputPlacementInput},
    rendering::CursorSnapshot,
    shell::SceneSurface,
};

pub(crate) struct NativeSources {
    pub(crate) session: libseat::LibSeatSessionNotifier,
    pub(crate) udev: UdevBackend,
    pub(crate) input: LibinputInputBackend,
    pub(crate) drm: Vec<NativeDrmSource>,
}

pub(crate) struct NativeBackend {
    devices: HashMap<u64, NativeDrmDevice>,
    input_devices: HashSet<String>,
    known_drm_nodes: HashMap<u64, PathBuf>,
    libinput: Libinput,
    session: libseat::LibSeatSession,
    clear_color: [f32; 4],
    started_at: Instant,
}

#[derive(Default)]
pub(crate) struct NativeRenderStatus {
    pub(crate) callback_outputs: Vec<Output>,
    pub(crate) output_count: usize,
    pub(crate) queued_count: usize,
    pub(crate) deferred_count: usize,
    pub(crate) no_damage_count: usize,
}

impl NativeBackend {
    pub(crate) fn new(clear_color: [f32; 4]) -> Result<(Self, NativeSources), NativeBackendError> {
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
        let input = LibinputInputBackend::new(libinput.clone());

        let mut backend = Self {
            devices: HashMap::new(),
            input_devices: HashSet::new(),
            known_drm_nodes,
            libinput,
            session,
            clear_color,
            started_at: Instant::now(),
        };
        let drm = if backend.session.is_active() {
            backend.open_missing_drm_devices()
        } else {
            Vec::new()
        };
        backend.reconfigure_output_positions();
        if backend.session.is_active() && !backend.has_outputs() {
            return Err(NativeBackendError::NoUsableOutputs);
        }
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
        self.devices.remove(&device_id);
        self.reconfigure_output_positions();
    }

    pub(crate) fn handle_session_event(
        &mut self,
        event: SessionEvent,
    ) -> Result<Vec<NativeDrmSource>, NativeBackendError> {
        match event {
            SessionEvent::PauseSession => {
                info!("pausing native session devices");
                self.libinput.suspend();
                for device in self.devices.values_mut() {
                    device.pause();
                }
                Ok(Vec::new())
            }
            SessionEvent::ActivateSession => {
                info!("resuming native session devices");
                self.libinput
                    .resume()
                    .map_err(|()| NativeBackendError::LibinputResume)?;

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
                self.reconfigure_output_positions();
                Ok(sources)
            }
        }
    }

    pub(crate) fn change_vt(&mut self, vt: i32) -> Result<(), libseat::Error> {
        self.session.change_vt(vt)
    }

    pub(crate) fn handle_udev_event(&mut self, event: UdevEvent) -> Option<NativeDrmSource> {
        match event {
            UdevEvent::Added { device_id, path } => {
                self.known_drm_nodes.insert(device_id, path.clone());
                info!(device_id, ?path, "DRM device appeared");
                self.session
                    .is_active()
                    .then(|| self.open_drm_device(device_id, path))
                    .flatten()
            }
            UdevEvent::Changed { device_id } => {
                if !self.session.is_active() {
                    debug!(device_id, "deferring DRM change while session is paused");
                } else if let Some(device) = self.devices.get_mut(&device_id) {
                    if let Err(error) = device.rebuild_outputs() {
                        warn!(
                            device_id,
                            path = ?device.path(),
                            %error,
                            "failed to refresh changed DRM device"
                        );
                    }
                    self.reconfigure_output_positions();
                } else if let Some(path) = self.known_drm_nodes.get(&device_id).cloned() {
                    return self.open_drm_device(device_id, path);
                }
                None
            }
            UdevEvent::Removed { device_id } => {
                self.known_drm_nodes.remove(&device_id);
                if let Some(device) = self.devices.remove(&device_id) {
                    info!(
                        device_id,
                        path = ?device.path(),
                        "retired removed DRM device"
                    );
                } else {
                    debug!(device_id, "removed DRM device was not open");
                }
                self.reconfigure_output_positions();
                None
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

    pub(crate) fn placement_inputs(&self) -> Vec<OutputPlacementInput> {
        self.outputs()
            .into_iter()
            .map(|(output, size)| OutputPlacementInput::new(output.name(), (size.w, size.h)))
            .collect()
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        let mut changed = false;
        for output in self
            .devices
            .values_mut()
            .flat_map(NativeDrmDevice::outputs_mut)
        {
            let Some(placement) = placements
                .iter()
                .find(|placement| placement.name() == output.name())
            else {
                continue;
            };
            let location = output.output().current_location();
            if (location.x, location.y) == placement.location() {
                continue;
            }
            output.set_position(placement.location());
            changed = true;
        }
        changed
    }

    pub(crate) fn render(
        &mut self,
        surfaces: &[SceneSurface],
        cursor: &CursorSnapshot,
    ) -> Result<NativeRenderStatus, NativeBackendError> {
        if !self.session.is_active() {
            return Ok(NativeRenderStatus::default());
        }
        let mut status = NativeRenderStatus::default();
        for device in self.devices.values_mut() {
            let outcomes = device
                .render(surfaces, cursor)
                .map_err(|(output, source)| NativeBackendError::RenderOutput { output, source })?;
            for (output, outcome) in outcomes {
                status.output_count += 1;
                match outcome {
                    RenderOutcome::Queued => status.queued_count += 1,
                    RenderOutcome::Deferred => status.deferred_count += 1,
                    RenderOutcome::NoDamage => status.no_damage_count += 1,
                }
                trace!(
                    output = output.name(),
                    ?outcome,
                    "native output render outcome"
                );
                if outcome == RenderOutcome::NoDamage {
                    status.callback_outputs.push(output);
                }
            }
        }
        if status.output_count == 0 {
            return Err(NativeBackendError::NoUsableOutputs);
        }
        Ok(status)
    }

    pub(crate) fn complete_page_flip(
        &mut self,
        device_id: u64,
        crtc: crtc::Handle,
    ) -> Result<Option<(Output, FrameCompletion)>, NativeBackendError> {
        let Some(device) = self.devices.get_mut(&device_id) else {
            return Ok(None);
        };
        let Some(output) = device.output_for_crtc_mut(crtc) else {
            return Ok(None);
        };
        let name = output.name().to_owned();
        output
            .complete_page_flip()
            .map(|completion| Some((output.output().clone(), completion)))
            .map_err(|source| NativeBackendError::FrameSubmitted {
                output: name,
                source,
            })
    }

    pub(crate) fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub(crate) fn set_clear_color(&mut self, clear_color: [f32; 4]) {
        self.clear_color = clear_color;
        for device in self.devices.values_mut() {
            device.set_clear_color(clear_color);
        }
    }

    pub(crate) fn dmabuf_feedback(&self) -> Option<smithay::wayland::dmabuf::DmabufFeedback> {
        let mut device_ids = self.devices.keys().copied().collect::<Vec<_>>();
        device_ids.sort_unstable();
        for device_id in device_ids {
            let device = &self.devices[&device_id];
            match device.dmabuf_feedback() {
                Ok(feedback) => return Some(feedback),
                Err(error) => {
                    warn!(
                        device_id,
                        path = ?device.path(),
                        %error,
                        "GPU cannot advertise DMA-BUF feedback"
                    );
                }
            }
        }
        None
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        let mut device_ids = self.devices.keys().copied().collect::<Vec<_>>();
        device_ids.sort_unstable();
        device_ids.into_iter().any(|device_id| {
            self.devices
                .get_mut(&device_id)
                .is_some_and(|device| device.import_dmabuf(dmabuf))
        })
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
        match NativeDrmDevice::open(device_id, path.clone(), &mut self.session, self.clear_color) {
            Ok((device, source)) => {
                self.devices.insert(device_id, device);
                self.reconfigure_output_positions();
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

    fn reconfigure_output_positions(&mut self) {
        let mut outputs = self
            .devices
            .values_mut()
            .flat_map(NativeDrmDevice::outputs_mut)
            .collect::<Vec<_>>();
        outputs.sort_by(|first, second| first.name().cmp(second.name()));

        let mut x = 0;
        for output in outputs {
            output.set_position((x, 0));
            x += output.logical_size().w;
        }
    }
}

impl Drop for NativeBackend {
    fn drop(&mut self) {
        info!(
            drm_devices = self.devices.len(),
            input_devices = self.input_devices.len(),
            "releasing native backend resources"
        );
        self.libinput.suspend();
        for device in self.devices.values_mut() {
            device.pause();
        }
        self.devices.clear();
    }
}
