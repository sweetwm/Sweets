use calloop::RegistrationToken;
use smithay::{
    backend::drm::DrmDeviceFd,
    reexports::wayland_server::{
        Client, Resource, backend::protocol::ProtocolError, protocol::wl_surface::WlSurface,
    },
    wayland::{
        compositor::{BufferAssignment, SurfaceAttributes, add_blocker, with_states},
        dmabuf::get_dmabuf,
        drm_syncobj::{
            DrmSyncPoint, DrmSyncPointSource, DrmSyncobjCachedState, DrmSyncobjHandler,
            DrmSyncobjState, supports_syncobj_eventfd,
        },
    },
};
use tracing::{info, warn};

use super::super::{State, client::compositor_state_for_client, security};

mod ledger;
pub(crate) use ledger::ExplicitSyncState;
use ledger::{ACQUIRE_WAIT_LIMIT, AcquireWait, CLIENT_ACQUIRE_WAIT_LIMIT, ExplicitSyncSnapshot};

fn pending_acquire_point(surface: &WlSurface) -> Option<DrmSyncPoint> {
    with_states(surface, |states| {
        let has_new_dmabuf = states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
            .as_ref()
            .is_some_and(|assignment| match assignment {
                BufferAssignment::NewBuffer(buffer) => get_dmabuf(buffer).is_ok(),
                _ => false,
            });
        has_new_dmabuf
            .then(|| {
                states
                    .cached_state
                    .get::<DrmSyncobjCachedState>()
                    .pending()
                    .acquire_point
                    .clone()
            })
            .flatten()
    })
}

impl State {
    pub(crate) fn set_explicit_sync_event_loop<F, C>(&mut self, registrar: F, canceller: C)
    where
        F: FnMut(DrmSyncPointSource, Client, u64) -> Result<RegistrationToken, String> + 'static,
        C: FnMut(RegistrationToken) + 'static,
    {
        self.explicit_sync.registrar = Some(Box::new(registrar));
        self.explicit_sync.canceller = Some(Box::new(canceller));
    }

    pub(crate) fn install_explicit_sync(&mut self, device_id: u64, import_device: DrmDeviceFd) {
        self.explicit_sync.probed_device_id = Some(device_id);
        if !supports_syncobj_eventfd(&import_device) {
            info!(
                device_id,
                "Linux DRM timeline explicit sync is unavailable because syncobj eventfd is unsupported"
            );
            return;
        }
        self.explicit_sync.protocol = Some(DrmSyncobjState::new_with_filter::<Self, _>(
            &self.display_handle,
            import_device,
            security::client_can_use_explicit_sync,
        ));
        self.explicit_sync.import_device_id = Some(device_id);
        info!(
            device_id,
            acquire_wait_limit = ACQUIRE_WAIT_LIMIT,
            per_client_limit = CLIENT_ACQUIRE_WAIT_LIMIT,
            "advertising Linux DRM timeline explicit synchronization"
        );
    }

    pub(crate) fn explicit_sync_snapshot(&self) -> ExplicitSyncSnapshot {
        self.explicit_sync.snapshot()
    }

    pub(crate) fn prepare_explicit_sync_commit(&mut self, surface: &WlSurface) {
        let Some(acquire_point) = pending_acquire_point(surface) else {
            return;
        };
        let Some(client) = surface.client() else {
            return;
        };
        let client_id = client.id();
        let client_waits = self
            .explicit_sync
            .waits_per_client
            .get(&client_id)
            .copied()
            .unwrap_or_default();
        if self.explicit_sync.waits.len() >= ACQUIRE_WAIT_LIMIT
            || client_waits >= CLIENT_ACQUIRE_WAIT_LIMIT
        {
            self.reject_acquire(surface, &client, "explicit-sync acquire-wait limit reached");
            return;
        }
        let Ok((blocker, source)) = acquire_point.generate_blocker() else {
            self.reject_acquire(
                surface,
                &client,
                "explicit-sync acquire event source is unavailable",
            );
            return;
        };
        let wait_id = self.explicit_sync.next_wait_id;
        self.explicit_sync.next_wait_id = self.explicit_sync.next_wait_id.wrapping_add(1).max(1);
        let Some(registrar) = self.explicit_sync.registrar.as_mut() else {
            self.reject_acquire(
                surface,
                &client,
                "explicit-sync event-loop registrar is absent",
            );
            return;
        };
        let registration = match registrar(source, client.clone(), wait_id) {
            Ok(registration) => registration,
            Err(error) => {
                warn!(%error, "could not register explicit-sync acquire source");
                self.reject_acquire(
                    surface,
                    &client,
                    "explicit-sync acquire source registration failed",
                );
                return;
            }
        };
        add_blocker(surface, blocker);
        self.explicit_sync.waits.insert(
            wait_id,
            AcquireWait {
                client: client_id.clone(),
                surface: surface.downgrade(),
                registration,
            },
        );
        *self
            .explicit_sync
            .waits_per_client
            .entry(client_id)
            .or_default() += 1;
        self.explicit_sync.waits_registered += 1;
    }

    fn reject_acquire(&mut self, surface: &WlSurface, client: &Client, message: &str) {
        self.explicit_sync.degraded_failures += 1;
        warn!(message, "disconnecting explicit-sync client");
        client.kill(
            &self.display_handle,
            ProtocolError {
                code: 0,
                object_id: surface.id().protocol_id(),
                object_interface: WlSurface::interface().name.to_owned(),
                message: message.to_owned(),
            },
        );
    }

    pub(crate) fn explicit_sync_acquire_ready(&mut self, wait_id: u64, client: &Client) {
        if self.explicit_sync.remove_wait(wait_id).is_none() {
            return;
        }
        self.explicit_sync.waits_completed += 1;
        let display = self.display_handle.clone();
        compositor_state_for_client(client).blocker_cleared(self, &display);
    }

    pub(crate) fn cancel_explicit_sync_surface(&mut self, surface: &WlSurface) {
        let wait_ids = self
            .explicit_sync
            .waits
            .iter()
            .filter_map(|(wait_id, wait)| {
                wait.surface
                    .upgrade()
                    .is_ok_and(|candidate| candidate == *surface)
                    .then_some(*wait_id)
            })
            .collect::<Vec<_>>();
        let registrations = wait_ids
            .into_iter()
            .filter_map(|wait_id| self.explicit_sync.remove_wait(wait_id))
            .map(|wait| wait.registration)
            .collect::<Vec<_>>();
        if let Some(canceller) = self.explicit_sync.canceller.as_mut() {
            for registration in registrations {
                canceller(registration);
            }
        }
    }

    pub(crate) fn sync_explicit_sync_device(&mut self, device: Option<(u64, DrmDeviceFd)>) {
        match (self.explicit_sync.protocol.as_mut(), device) {
            (None, Some((device_id, import_device))) => {
                if self.explicit_sync.probed_device_id != Some(device_id) {
                    self.install_explicit_sync(device_id, import_device);
                }
            }
            (Some(protocol), Some((device_id, import_device))) => {
                if self.explicit_sync.import_device_id != Some(device_id) {
                    protocol.update_device(import_device);
                    self.explicit_sync.import_device_id = Some(device_id);
                    info!(device_id, "updated explicit-sync DRM import device");
                }
            }
            (Some(protocol), None) if self.explicit_sync.import_device_id.take().is_some() => {
                let _ = protocol.close_device();
                info!("suspended explicit-sync timeline imports with the native DRM session");
            }
            _ => {}
        }
    }

    pub(crate) fn shutdown_explicit_sync(
        &mut self,
        loop_handle: &calloop::LoopHandle<'static, State>,
    ) {
        let registrations = self
            .explicit_sync
            .waits
            .drain()
            .map(|(_, wait)| wait.registration)
            .collect::<Vec<_>>();
        self.explicit_sync.waits_per_client.clear();
        for registration in registrations {
            loop_handle.remove(registration);
        }
        self.sync_explicit_sync_device(None);
        self.explicit_sync.registrar = None;
        self.explicit_sync.canceller = None;
    }
}

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.explicit_sync.import_device_id?;
        self.explicit_sync.protocol.as_mut()
    }
}

#[cfg(test)]
mod tests;
