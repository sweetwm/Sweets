use tracing::info;

use super::{
    DrmSyncobjState, NativeSourceTokens, RetiredDrmDevice, RuntimeDisplay, RuntimeLoop, State,
};

// Declaration order also protects cleanup when a State or Display destructor unwinds
pub(super) struct ShutdownOwners {
    pub(super) state: Option<State>,
    pub(super) display: Option<RuntimeDisplay>,
    pub(super) import: Option<DrmSyncobjState>,
    pub(super) devices: Vec<RetiredDrmDevice>,
    pub(super) native_sources: Option<NativeSourceTokens>,
    pub(super) event_loop: Option<RuntimeLoop>,
}

impl ShutdownOwners {
    pub(super) fn finish(&mut self) {
        self.retire_native_backend();
        if self.native_sources.is_none() {
            info!("late runtime teardown phase: releasing event-loop sources");
            drop(self.event_loop.take());
            info!("late runtime teardown phase complete: released event-loop sources");
        }
        if let Some(state) = self.state.take() {
            info!("late runtime teardown phase: releasing compositor and protocol state");
            drop(state);
            info!("late runtime teardown phase complete: released compositor and protocol state");
        }
        if let Some(display) = self.display.take() {
            info!("late runtime teardown phase: releasing Wayland display");
            drop(display);
            info!("late runtime teardown phase complete: released Wayland display");
        }
        drop(self.import.take());
        self.devices.clear();
        if let (Some(mut sources), Some(event_loop)) =
            (self.native_sources.take(), &self.event_loop)
        {
            sources.remove_session_source(&event_loop.handle());
            info!("native shutdown complete");
        }
        drop(self.event_loop.take());
    }
}

impl Drop for ShutdownOwners {
    fn drop(&mut self) {
        self.finish();
    }
}
