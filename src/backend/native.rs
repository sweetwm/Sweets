mod device;
mod error;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use calloop::RegistrationToken;
use smithay::{
    backend::{
        input::{Device, DeviceCapability, InputEvent},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        session::{Event as SessionEvent, Session, libseat},
        udev::{UdevBackend, UdevEvent},
    },
    reexports::input::Libinput,
};
use tracing::{debug, info, warn};

use self::device::NativeDrmDevice;
pub(crate) use self::{device::NativeDrmSource, error::NativeBackendError};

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
}

impl NativeBackend {
    pub(crate) fn new() -> Result<(Self, NativeSources), NativeBackendError> {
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
        };
        let drm = if backend.session.is_active() {
            backend.open_missing_drm_devices()
        } else {
            Vec::new()
        };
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
    }

    pub(crate) fn handle_session_event(&mut self, event: SessionEvent) -> Vec<NativeDrmSource> {
        match event {
            SessionEvent::PauseSession => {
                info!("pausing native session devices");
                self.libinput.suspend();
                for device in self.devices.values_mut() {
                    device.pause();
                }
                Vec::new()
            }
            SessionEvent::ActivateSession => {
                info!("resuming native session devices");
                if self.libinput.resume().is_err() {
                    warn!("failed to resume libinput device discovery");
                }

                for device in self.devices.values_mut() {
                    match device.activate() {
                        Ok(()) => {
                            if let Err(error) = device.refresh_connectors() {
                                warn!(
                                    device_id = device.id(),
                                    path = ?device.path(),
                                    %error,
                                    "failed to refresh DRM connectors after session resume"
                                );
                            }
                        }
                        Err(error) => {
                            warn!(
                                device_id = device.id(),
                                path = ?device.path(),
                                %error,
                                "failed to reactivate DRM device"
                            );
                        }
                    }
                }
                self.open_missing_drm_devices()
            }
        }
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
                } else if let Some(device) = self.devices.get_mut(&device_id)
                    && let Err(error) = device.refresh_connectors()
                {
                    warn!(
                        device_id,
                        path = ?device.path(),
                        %error,
                        "failed to refresh changed DRM device"
                    );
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

    pub(crate) fn handle_input_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::DeviceAdded { device } => {
                let id = device.id();
                self.input_devices.insert(id.clone());
                log_input_device("discovered", &id, &device);
            }
            InputEvent::DeviceRemoved { device } => {
                let id = device.id();
                self.input_devices.remove(&id);
                log_input_device("removed", &id, &device);
            }
            _ => {}
        }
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
        match NativeDrmDevice::open(device_id, path.clone(), &mut self.session) {
            Ok((device, source)) => {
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

fn log_input_device(action: &'static str, id: &str, device: &impl Device) {
    let capabilities = [
        (DeviceCapability::Keyboard, "keyboard"),
        (DeviceCapability::Pointer, "pointer"),
        (DeviceCapability::Touch, "touch"),
        (DeviceCapability::TabletTool, "tablet-tool"),
        (DeviceCapability::TabletPad, "tablet-pad"),
        (DeviceCapability::Gesture, "gesture"),
        (DeviceCapability::Switch, "switch"),
    ]
    .into_iter()
    .filter_map(|(capability, name)| device.has_capability(capability).then_some(name))
    .collect::<Vec<_>>();

    info!(
        action,
        id,
        name = %device.name(),
        syspath = ?device.syspath(),
        ?capabilities,
        "native input device"
    );
}
