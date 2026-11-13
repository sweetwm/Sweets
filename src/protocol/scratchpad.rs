use smithay::backend::input::InputTime;
use std::time::Instant;
use sweets_config::{ScratchpadAction, ScratchpadName};

use super::{State, pointer_extensions::PointerSuspension};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ScratchpadRequestError {
    Locked,
    Unknown,
    Unavailable(&'static str),
}

impl State {
    pub(crate) fn scratchpad_snapshot(
        &self,
        name: &ScratchpadName,
    ) -> Option<crate::desktop::ScratchpadSnapshot> {
        self.shell.scratchpad_snapshot(name)
    }

    pub(crate) fn scratchpad_snapshots(&self) -> Vec<crate::desktop::ScratchpadSnapshot> {
        self.shell.scratchpad_snapshots()
    }

    pub(in crate::protocol) fn scratchpad_keyboard_focus_changed(&mut self) {
        if self.session_lock_requested() {
            return;
        }
        let next = self
            .keyboard
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .and_then(|surface| self.shell.keyboard_focus_view(&surface));
        // popup and temporary layer focus keep the last family's eligibility
        if let Some(next) = next
            && self.shell.scratchpad_keyboard_focus_changed(next)
        {
            self.sync_foreign_toplevel_protocol();
            self.sync_surface_output_membership();
            self.redraw_requested = true;
        }
    }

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

    pub(in crate::protocol) fn scratchpad_action_admitted(
        &self,
        name: &ScratchpadName,
        action: ScratchpadAction,
    ) -> bool {
        self.scratchpad_action_admission(name, action).is_ok()
    }

    fn scratchpad_action_admission(
        &self,
        name: &ScratchpadName,
        action: ScratchpadAction,
    ) -> Result<(), ScratchpadRequestError> {
        if self.session_lock_requested() {
            return Err(ScratchpadRequestError::Locked);
        }
        if !self.scratchpad_backend_active()
            || self.overview_owns_input()
            || self.window_grab_active()
            || self.pointer.is_grabbed()
            || self.keyboard.is_grabbed()
        {
            tracing::debug!(%name, "scratchpad request refused while locked or grabbed");
            return Err(ScratchpadRequestError::Unavailable(
                "scratchpad action is suppressed while inactive or grabbed",
            ));
        }
        if !matches!(action, ScratchpadAction::Hide)
            && self
                .shell
                .selected_output_name()
                .is_none_or(|name| !self.output_is_powered(name))
        {
            tracing::debug!(%name, "scratchpad request refused: no powered destination");
            return Err(ScratchpadRequestError::Unavailable(
                "no powered scratchpad destination",
            ));
        }
        Ok(())
    }

    pub(crate) fn request_scratchpad(
        &mut self,
        name: &ScratchpadName,
        action: ScratchpadAction,
    ) -> Result<crate::desktop::ScratchpadRequestOutcome, ScratchpadRequestError> {
        if self.session_lock_requested() {
            return Err(ScratchpadRequestError::Locked);
        }
        let entry = self
            .shell
            .scratchpad_snapshot(name)
            .ok_or(ScratchpadRequestError::Unknown)?;
        if !entry.active && entry.root.is_none() {
            return Err(ScratchpadRequestError::Unavailable(
                "retired scratchpad has no attached root",
            ));
        }
        self.scratchpad_action_admission(name, action)?;
        let now = Instant::now();
        let lifetime = self.spawn_origin.token_lifetime();
        let (outcome, result) = self.shell.request_scratchpad(name, action, now, lifetime);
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
        Ok(result)
    }
}
