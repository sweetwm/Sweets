//! test-only emulation of explicit-sync acquire blockers.

use std::env;

use smithay::{
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    wayland::compositor::{Barrier, BufferAssignment, SurfaceAttributes, with_states},
};
use tracing::{info, warn};

/// commits held back by one turn to emulate an acquire fence.
pub(crate) struct DeferredCommits {
    pending: Vec<(Client, Barrier)>,
}

impl DeferredCommits {
    /// reads `SWEETS_TEST_DEFER_COMMITS`, which must be `0` or `1`.
    ///
    /// `native` is rejected outright: deferring commits on real hardware would
    /// add latency to a live session for no benefit, and the ordering it
    /// emulates is already present there.
    pub(crate) fn from_env(backend_is_native: bool) -> Option<Self> {
        let value = env::var("SWEETS_TEST_DEFER_COMMITS").ok()?;
        match value.trim() {
            "" | "0" => None,
            "1" => {
                if backend_is_native {
                    warn!(
                        "ignoring SWEETS_TEST_DEFER_COMMITS on the native backend, \
                         which already applies commits behind real acquire fences"
                    );
                    return None;
                }
                info!(
                    "deferring buffered commits by one turn to emulate explicit-sync \
                     acquire ordering"
                );
                Some(Self {
                    pending: Vec::new(),
                })
            }
            other => {
                warn!(value = other, "SWEETS_TEST_DEFER_COMMITS must be 0 or 1");
                None
            }
        }
    }

    /// returns a blocker for one buffered commit, or `None` when this commit
    /// carries no buffer and therefore no acquire point on real hardware.
    pub(crate) fn defer(&mut self, surface: &WlSurface) -> Option<Barrier> {
        if !attaches_buffer(surface) {
            return None;
        }
        let client = surface.client()?;
        let barrier = Barrier::new(false);
        self.pending.push((client, barrier.clone()));
        Some(barrier)
    }

    /// signals every held commit and returns the clients whose blockers must be
    /// re-evaluated. Called once per turn, after the previous render.
    pub(crate) fn release(&mut self) -> Vec<Client> {
        let mut clients = Vec::with_capacity(self.pending.len());
        for (client, barrier) in self.pending.drain(..) {
            barrier.signal();
            if !clients.contains(&client) {
                clients.push(client);
            }
        }
        clients
    }
}

/// true when this commit attaches a new buffer.
///
/// only such a commit would carry an acquire point, so state-only commits must
/// stay immediate or the emulation would delay more than hardware does.
fn attaches_buffer(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
            .as_ref()
            .is_some_and(|assignment| matches!(assignment, BufferAssignment::NewBuffer(_)))
    })
}
