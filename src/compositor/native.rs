use std::path::Path;

use calloop::{EventLoop, LoopHandle, RegistrationToken};
use smithay::backend::{
    drm::{DrmEvent, DrmEventMetadata},
    session::Event as SessionEvent,
    udev::UdevEvent,
};
use tracing::{debug, info, trace, warn};

use crate::backend::{NativeBackend, NativeDrmSource, NativeSources};

use super::{ResultContext, RuntimeError, RuntimeState};

pub(super) fn install_sources(
    event_loop: &mut EventLoop<'static, RuntimeState>,
    backend: &mut NativeBackend,
    sources: NativeSources,
) -> Result<(), RuntimeError> {
    let loop_handle = event_loop.handle();
    let session_loop_handle = loop_handle.clone();
    loop_handle
        .insert_source(sources.session, move |event, _, state| {
            state.handle_native_session_event(event, &session_loop_handle);
        })
        .map_err(calloop::Error::from)
        .context("registering the native session source")?;

    let udev_loop_handle = loop_handle.clone();
    loop_handle
        .insert_source(sources.udev, move |event, _, state| {
            state.handle_native_udev_event(event, &udev_loop_handle);
        })
        .map_err(calloop::Error::from)
        .context("registering the udev source")?;

    loop_handle
        .insert_source(sources.input, |event, _, state| {
            if let Some(backend) = state.backend.native_mut() {
                backend.handle_input_event(event);
            }
        })
        .map_err(calloop::Error::from)
        .context("registering the libinput source")?;

    for source in sources.drm {
        let device_id = source.device_id;
        match install_drm_source(&loop_handle, source) {
            Ok(token) => backend.record_drm_token(device_id, token),
            Err(error) => {
                backend.discard_drm_device(device_id);
                return Err(error);
            }
        }
    }
    Ok(())
}

impl RuntimeState {
    fn handle_native_session_event(
        &mut self,
        event: SessionEvent,
        loop_handle: &LoopHandle<'static, RuntimeState>,
    ) {
        let sources = match self.backend.native_mut() {
            Some(backend) => backend.handle_session_event(event),
            None => return,
        };
        for source in sources {
            self.install_dynamic_drm_source(loop_handle, source);
        }
    }

    fn handle_native_udev_event(
        &mut self,
        event: UdevEvent,
        loop_handle: &LoopHandle<'static, RuntimeState>,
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
        let source = match self.backend.native_mut() {
            Some(backend) => backend.handle_udev_event(event),
            None => return,
        };
        if let Some(source) = source {
            self.install_dynamic_drm_source(loop_handle, source);
        }
    }

    fn install_dynamic_drm_source(
        &mut self,
        loop_handle: &LoopHandle<'static, RuntimeState>,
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
}

fn install_drm_source(
    loop_handle: &LoopHandle<'static, RuntimeState>,
    source: NativeDrmSource,
) -> Result<RegistrationToken, RuntimeError> {
    let path = source.path;
    loop_handle
        .insert_source(source.notifier, move |event, metadata, _state| {
            log_drm_event(&path, &event, metadata.as_ref());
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
