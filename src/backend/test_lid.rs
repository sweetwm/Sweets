//! test-only lid switch for backends that have no hardware one.

use std::env;

use tracing::{info, warn};

pub(crate) struct TestLid {
    closed: bool,
}

impl TestLid {
    pub(crate) fn from_env(backend_is_native: bool) -> Option<Self> {
        let value = env::var("SWEETS_TEST_LID").ok()?;
        let closed = match value.trim() {
            "" => return None,
            "open" => false,
            "closed" => true,
            other => {
                warn!(value = other, "SWEETS_TEST_LID must be open or closed");
                return None;
            }
        };
        if backend_is_native {
            warn!("ignoring SWEETS_TEST_LID on the native backend, which has a real lid switch");
            return None;
        }
        info!(
            closed,
            "injecting a test lid switch; SIGUSR1 shuts it and SIGUSR2 opens it"
        );
        Some(Self { closed })
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// moves the injected lid, reporting whether it actually changed
    pub(crate) fn set_closed(&mut self, closed: bool) -> bool {
        let changed = self.closed != closed;
        self.closed = closed;
        if changed {
            info!(closed, "test lid switch moved");
        }
        changed
    }
}
