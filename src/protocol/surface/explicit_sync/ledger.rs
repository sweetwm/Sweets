use std::collections::HashMap;

use calloop::RegistrationToken;
use smithay::{
    reexports::wayland_server::{Client, Weak, backend::ClientId, protocol::wl_surface::WlSurface},
    wayland::drm_syncobj::{DrmSyncPointSource, DrmSyncobjState},
};

pub(crate) const ACQUIRE_WAIT_LIMIT: usize = 256;
pub(super) const CLIENT_ACQUIRE_WAIT_LIMIT: usize = 64;

pub(super) type AcquireRegistrar =
    Box<dyn FnMut(DrmSyncPointSource, u64) -> Result<RegistrationToken, String>>;
pub(super) type AcquireCanceller = Box<dyn FnMut(RegistrationToken)>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ExplicitSyncSnapshot {
    pub(crate) supported: bool,
    pub(crate) effective: bool,
    pub(crate) pending_acquire_waits: usize,
    pub(crate) acquire_wait_limit: usize,
    pub(crate) waits_registered: u64,
    pub(crate) waits_completed: u64,
    pub(crate) degraded_failures: u64,
}

pub(super) struct AcquireWait {
    pub(super) client: Client,
    pub(super) surface: Weak<WlSurface>,
    pub(super) registration: RegistrationToken,
}

pub(crate) struct ExplicitSyncState {
    pub(super) protocol: Option<DrmSyncobjState>,
    pub(super) registrar: Option<AcquireRegistrar>,
    pub(super) canceller: Option<AcquireCanceller>,
    pub(super) probed_device_id: Option<u64>,
    pub(super) import_device_id: Option<u64>,
    pub(super) waits: HashMap<u64, AcquireWait>,
    pub(super) waits_per_client: HashMap<ClientId, usize>,
    pub(super) cancelled_clients: Vec<Client>,
    pub(super) next_wait_id: u64,
    pub(super) waits_registered: u64,
    pub(super) waits_completed: u64,
    pub(super) degraded_failures: u64,
}

impl ExplicitSyncState {
    pub(crate) fn new() -> Self {
        Self {
            protocol: None,
            registrar: None,
            canceller: None,
            probed_device_id: None,
            import_device_id: None,
            waits: HashMap::new(),
            waits_per_client: HashMap::new(),
            cancelled_clients: Vec::new(),
            next_wait_id: 1,
            waits_registered: 0,
            waits_completed: 0,
            degraded_failures: 0,
        }
    }

    pub(super) fn snapshot(&self) -> ExplicitSyncSnapshot {
        ExplicitSyncSnapshot {
            supported: self.protocol.is_some(),
            effective: self.protocol.is_some() && self.import_device_id.is_some(),
            pending_acquire_waits: self.waits.len(),
            acquire_wait_limit: ACQUIRE_WAIT_LIMIT,
            waits_registered: self.waits_registered,
            waits_completed: self.waits_completed,
            degraded_failures: self.degraded_failures,
        }
    }

    pub(super) fn remove_wait(&mut self, wait_id: u64) -> Option<AcquireWait> {
        let wait = self.waits.remove(&wait_id)?;
        let client_id = wait.client.id();
        if let Some(count) = self.waits_per_client.get_mut(&client_id) {
            *count -= 1;
            if *count == 0 {
                self.waits_per_client.remove(&client_id);
            }
        }
        Some(wait)
    }
}
