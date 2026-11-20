use std::{
    os::unix::net::UnixStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use smithay::{
    reexports::wayland_server::{
        Client, Resource,
        backend::{ClientData, ClientId, DisconnectReason},
        protocol::wl_surface::WlSurface,
    },
    wayland::compositor::CompositorClientState,
    xwayland::XWaylandClientData,
};
use tracing::{debug, trace};

use super::{State, responsiveness::ClientProcess};
use crate::compositor::xwayland::InternalXWaylandIdentity;

pub(crate) struct ConnectionData {
    pub(in crate::protocol) compositor: CompositorClientState,
    pub(in crate::protocol) disconnect_pending: Arc<AtomicBool>,
    pub(in crate::protocol) restricted: bool,
    sandbox: sweets_config::SandboxIdentity,
    /// the process that connected, which a force close signals
    pub(in crate::protocol) process: Option<ClientProcess>,
    /// the privileged protocol groups this client may bind, fixed at connect
    pub(in crate::protocol) permissions: sweets_config::PermissionSet,
    /// primary selection global visibility, fixed when this client connects
    pub(in crate::protocol) primary_selection: bool,
}

pub(in crate::protocol) fn client_may_use_primary_selection(client: &Client) -> bool {
    let allowed = client
        .get_data::<ConnectionData>()
        .is_some_and(|data| data.primary_selection);
    if !allowed {
        debug!(client = ?client.id(), "hid primary-selection global from client");
    }
    allowed
}

pub(crate) fn compositor_state_for_client(client: &Client) -> &CompositorClientState {
    if let Some(data) = client.get_data::<ConnectionData>() {
        return &data.compositor;
    }
    if let Some(data) = client.get_data::<XWaylandClientData>() {
        let trusted = data
            .user_data()
            .get::<InternalXWaylandIdentity>()
            .is_some_and(|identity| identity.generation() > 0);
        if !trusted {
            unreachable!("XWayland client is missing Sweets' internal identity");
        }
        return &data.compositor_state;
    }
    unreachable!("Sweets registered a client without compositor state")
}

pub(crate) fn surface_sandbox_identity(surface: &WlSurface) -> sweets_config::SandboxIdentity {
    surface
        .client()
        .and_then(|client| {
            client
                .get_data::<ConnectionData>()
                .map(|data| data.sandbox.clone())
        })
        .unwrap_or_default()
}

pub(crate) fn surface_client_scale(surface: &WlSurface) -> f64 {
    surface
        .client()
        .map(|client| compositor_state_for_client(&client).client_scale())
        .filter(|scale| scale.is_finite() && *scale >= 1.0)
        .unwrap_or(1.0)
}

/// the connecting client's cached PID, for inspection
pub(crate) fn surface_client_pid(surface: &WlSurface) -> Option<i32> {
    client_pid(&surface.client()?)
}

pub(super) fn client_pid(client: &Client) -> Option<i32> {
    let process = client.get_data::<ConnectionData>()?.process.as_ref()?;
    let pid = process.pid();
    (pid > 0).then_some(pid)
}

impl State {
    pub(crate) fn disconnect_surface_clients(&self) -> usize {
        let mut clients = Vec::<Client>::new();
        for client in self
            .timing_surfaces
            .iter()
            .filter_map(|surface| surface.upgrade().ok().and_then(|surface| surface.client()))
        {
            if !clients.iter().any(|known| known.id() == client.id()) {
                clients.push(client);
            }
        }
        let count = clients.len();
        let backend = self.display_handle.backend_handle();
        for client in clients {
            backend.kill_client(client.id(), DisconnectReason::ConnectionClosed);
        }
        count
    }

    pub(crate) fn new_connection_data(&self, stream: &UnixStream) -> ConnectionData {
        self.connection_data(stream, false, sweets_config::SandboxIdentity::default())
    }

    pub(crate) fn new_restricted_connection_data(
        &self,
        stream: &UnixStream,
        sandbox: sweets_config::SandboxIdentity,
    ) -> ConnectionData {
        self.connection_data(stream, true, sandbox)
    }

    fn connection_data(
        &self,
        stream: &UnixStream,
        restricted: bool,
        sandbox: sweets_config::SandboxIdentity,
    ) -> ConnectionData {
        let process = ClientProcess::from_stream(stream);
        let permissions = if restricted {
            // a security context already hides every privileged global
            sweets_config::PermissionSet::NONE
        } else {
            self.resolve_client_permissions(process.as_ref())
        };
        ConnectionData {
            compositor: CompositorClientState::default(),
            disconnect_pending: Arc::clone(&self.disconnect_pending),
            restricted,
            sandbox,
            process,
            permissions,
            primary_selection: self.primary_selection_enabled,
        }
    }
}

impl ClientData for ConnectionData {
    fn initialized(&self, _client_id: ClientId) {
        trace!("initialized Wayland client");
    }

    fn disconnected(&self, _client_id: ClientId, reason: DisconnectReason) {
        self.disconnect_pending.store(true, Ordering::Release);
        debug!(?reason, "disconnected Wayland client");
    }
}
