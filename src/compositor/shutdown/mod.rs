use calloop::EventLoop;
use smithay::{reexports::wayland_server::Display, wayland::drm_syncobj::DrmSyncobjState};
use tracing::{info, warn};

use super::{Runtime, State, native::NativeSourceTokens};
use crate::backend::RetiredDrmDevice;

mod owners;
use owners::ShutdownOwners;

type RuntimeDisplay = Display<State>;
type RuntimeLoop = EventLoop<'static, State>;

impl Runtime {
    pub(super) fn teardown_late_runtime(&mut self) {
        if self.state.is_none() && self.display.is_none() && self.event_loop.is_none() {
            return;
        }
        let mut owners = ShutdownOwners {
            state: self.state.take(),
            display: self.display.take(),
            import: None,
            devices: Vec::new(),
            native_sources: None,
            event_loop: self.event_loop.take(),
        };
        owners.prepare(self.wayland_socket_token.take());
        owners.finish();
        info!("late runtime teardown complete");
    }
}

impl ShutdownOwners {
    fn prepare(&mut self, socket: Option<calloop::RegistrationToken>) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        state.shutdown_requested = true;
        self.import = state.take_explicit_sync_import();
        self.native_sources = state.native_sources.take();
        if let Some(event_loop) = &self.event_loop {
            let handle = event_loop.handle();
            if let Some(token) = socket {
                handle.remove(token);
            }
            state.cancel_native_queue_retry(&handle);
            state.cancel_native_recovery(&handle);
            state.shutdown_explicit_sync(&handle);
        }
        let clients = state.disconnect_surface_clients();
        if clients > 0 {
            info!(
                clients,
                "disconnecting surface clients before protocol import teardown"
            );
            if let Some(display) = self.display.as_mut()
                && let Err(error) = display.dispatch_clients(state)
            {
                warn!(%error, "could not dispatch Wayland client teardown");
            }
        }
        state.persist_remembered_geometry();
        info!("late runtime teardown phase: stopping background workers");
        state.shutdown_background_workers();
        info!("late runtime teardown phase complete: stopped background workers");
    }

    fn retire_native_backend(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let Some(backend) = state.backend.native_mut() else {
            return;
        };
        if let (Some(sources), Some(event_loop)) = (&mut self.native_sources, &self.event_loop) {
            sources.remove_data_sources(&event_loop.handle(), backend);
        }
        backend.shutdown_deferred(&mut self.devices);
    }
}
