//! what a shut laptop lid does to the outputs.

use tracing::{info, warn};

use crate::backend::output_config::PanelPolicy;

use super::State;

impl State {
    /// whether any lid this session has is shut
    fn lid_is_closed(&self) -> Option<bool> {
        match self.test_lid.as_ref() {
            Some(lid) => Some(lid.is_closed()),
            None => self.backend.lid_is_closed(),
        }
    }

    /// moves the injected test lid and applies the result at once
    pub(crate) fn set_test_lid_closed(&mut self, closed: bool) {
        let Some(lid) = self.test_lid.as_mut() else {
            return;
        };
        if lid.set_closed(closed) {
            self.refresh_panel_policy();
        }
    }

    /// takes the internal panels out of the topology while the lid is shut
    pub(crate) fn refresh_panel_policy(&mut self) {
        // the configuration is read first, so a session that turns this off
        // never walks the input devices
        let closed = self
            .active_config
            .current()
            .general()
            .lid_switch()
            .disables_panel()
            && self.lid_is_closed().unwrap_or(false);
        let policy = if closed {
            PanelPolicy::DisableInternal
        } else {
            PanelPolicy::Unchanged
        };
        // a paused session cannot drive outputs; activation applies the policy
        if !self.backend.set_panel_policy(policy) || !self.backend.rendering_active() {
            return;
        }
        // a failed change still synchronizes, because the rollback can add or lose an output
        if let Err(error) = self.backend.refresh_panel_outputs() {
            warn!(%error, "failed to apply the lid's output policy");
        } else if self.backend.panels_kept_as_last_output() {
            info!("the lid is shut but its panel is the only output left; keeping it on");
        } else {
            info!(?policy, "applied the lid's output policy");
        }
        self.sync_backend_outputs();
    }
}
