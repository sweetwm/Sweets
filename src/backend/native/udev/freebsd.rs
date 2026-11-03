use std::{
    collections::HashMap,
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
};

use calloop::{
    EventSource, Interest, Mode, Poll, PostAction, Readiness, Token, TokenFactory, generic::Generic,
};
use smithay::{
    backend::udev::{UdevEvent, all_gpus},
    reexports::{
        rustix::fs::stat,
        udev::{Event, MonitorBuilder, MonitorSocket},
    },
};
use tracing::{debug, warn};

type Devices = HashMap<u64, PathBuf>;

// device tracking follows Smithay's UdevBackend (MIT), with FreeBSD action decoding
pub(crate) struct UdevBackend {
    monitor: Generic<MonitorSocket>,
    devices: Devices,
}

impl UdevBackend {
    pub(in crate::backend::native) fn new(seat: &str) -> io::Result<Self> {
        let devices = all_gpus(seat)?
            .into_iter()
            .filter_map(|path| match stat(&path) {
                Ok(metadata) => Some((metadata.st_rdev, path)),
                Err(error) => {
                    warn!(?path, %error, "could not identify a FreeBSD DRM device");
                    None
                }
            })
            .collect();
        let socket = MonitorBuilder::new()?.match_subsystem("drm")?.listen()?;
        Ok(Self {
            monitor: Generic::new(socket, Interest::READ, Mode::Level),
            devices,
        })
    }

    pub(in crate::backend::native) fn device_list(&self) -> impl Iterator<Item = (u64, &Path)> {
        self.devices.iter().map(|(&id, path)| (id, path.as_path()))
    }
}

fn dispatch_event(
    event: Event,
    devices: &mut Devices,
    callback: &mut impl FnMut(UdevEvent, &mut Devices),
) {
    // libudev-devd supplies this getter without the ACTION property Event::event_type reads
    let action = event.action().and_then(OsStr::to_str);
    let Some(device_id) = event.devnum() else {
        debug!(
            ?action,
            "ignoring a FreeBSD DRM event without device identity"
        );
        return;
    };
    debug!(?action, device_id, "received FreeBSD DRM notification");
    match action {
        Some("add") => {
            if let Some(path) = event.devnode() {
                let path = path.to_path_buf();
                if devices.insert(device_id, path.clone()).is_none() {
                    callback(UdevEvent::Added { device_id, path }, devices);
                }
            }
        }
        Some("remove") => {
            if devices.remove(&device_id).is_some() {
                callback(UdevEvent::Removed { device_id }, devices);
            }
        }
        Some("change") => {
            if devices.contains_key(&device_id) {
                callback(UdevEvent::Changed { device_id }, devices);
            }
        }
        _ => debug!(?action, device_id, "ignoring an unknown FreeBSD DRM action"),
    }
}

impl EventSource for UdevBackend {
    type Event = UdevEvent;
    type Metadata = Devices;
    type Ret = ();
    type Error = io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> io::Result<PostAction>
    where
        F: FnMut(UdevEvent, &mut Devices),
    {
        let devices = &mut self.devices;
        self.monitor.process_events(readiness, token, |_, monitor| {
            // level readiness preserves queued notifications beyond this bounded batch
            for event in monitor.iter().take(64) {
                dispatch_event(event, devices, &mut callback);
            }
            Ok(PostAction::Continue)
        })
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.monitor.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.monitor.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.monitor.unregister(poll)
    }
}
