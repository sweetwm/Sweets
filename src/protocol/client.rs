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
    /// the process that connected, which a force close signals
    pub(in crate::protocol) process: Option<ClientProcess>,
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

pub(crate) fn surface_client_scale(surface: &WlSurface) -> f64 {
    surface
        .client()
        .map(|client| compositor_state_for_client(&client).client_scale())
        .filter(|scale| scale.is_finite() && *scale >= 1.0)
        .unwrap_or(1.0)
}

impl State {
    pub(crate) fn new_connection_data(&self, stream: &UnixStream) -> ConnectionData {
        self.connection_data(stream, false)
    }

    pub(crate) fn new_restricted_connection_data(&self, stream: &UnixStream) -> ConnectionData {
        self.connection_data(stream, true)
    }

    fn connection_data(&self, stream: &UnixStream, restricted: bool) -> ConnectionData {
        ConnectionData {
            compositor: CompositorClientState::default(),
            disconnect_pending: Arc::clone(&self.disconnect_pending),
            restricted,
            process: ClientProcess::from_stream(stream),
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
