use smithay::backend::input::InputTime;
use std::time::Instant;
use sweets_config::{ScratchpadAction, ScratchpadName};

use super::{State, pointer_extensions::PointerSuspension};

impl State {
    pub(crate) fn validate_scratchpads(
        &self,
        definitions: &[sweets_config::ScratchpadConfig],
    ) -> bool {
        self.shell.validate_scratchpads(definitions)
    }
    pub(crate) fn replace_scratchpads(&mut self, definitions: &[sweets_config::ScratchpadConfig]) {
        self.shell.replace_scratchpads(definitions);
        self.update_keyboard_focus();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.redraw_requested = true;
    }
    pub(crate) fn fail_scratchpad_launch(&mut self, name: &ScratchpadName, generation: u64) {
        self.shell.fail_scratchpad_launch(name, generation);
    }
    pub(crate) fn next_scratchpad_deadline(&self) -> Option<Instant> {
        self.shell.next_scratchpad_deadline()
    }

    pub(crate) fn hide_scratchpads(&mut self) {
        self.shell.hide_all_scratchpads();
    }

    pub(crate) fn expire_scratchpad_launches(&mut self, now: Instant) {
        self.shell.expire_scratchpad_launches(now);
    }

    pub(crate) fn request_scratchpad(
        &mut self,
        name: &ScratchpadName,
        action: ScratchpadAction,
    ) -> Option<crate::desktop::ScratchpadLaunch> {
        if self.session_lock_requested()
            || !self.scratchpad_backend_active()
            || self.overview_owns_input()
            || self.window_grab_active()
            || self.pointer.is_grabbed()
            || self.keyboard.is_grabbed()
        {
            tracing::debug!(%name, "scratchpad request refused while locked or grabbed");
            return None;
        }
        if !matches!(action, ScratchpadAction::Hide)
            && self
                .shell
                .selected_output_name()
                .is_none_or(|name| !self.output_is_powered(name))
        {
            return None;
        }
        let now = Instant::now();
        let lifetime = self.spawn_origin.token_lifetime();
        let (outcome, launch) = self.shell.request_scratchpad(name, action, now, lifetime);
        if outcome.switched {
            let time = InputTime::now();
            self.suspend_pointer_interactions(PointerSuspension::Topology, time);
            self.layers.clear_on_demand_focus();
            self.apply_keyboard_focus(outcome.focus);
            self.sync_foreign_toplevel_protocol();
            self.sync_surface_output_membership();
            self.repair_pointer();
            self.resume_pointer_interactions(PointerSuspension::Topology, time);
            self.redraw_requested = true;
        }
        launch
    }
}
