use crate::input::binding_modifiers_for;

use super::State;

impl State {
    pub(crate) fn refresh_binding_hold(&mut self, rendering_active: bool) {
        let Some((candidate, modifiers)) = self.input.hold_candidate() else {
            return;
        };
        let reason = candidate
            .cancel_reason(
                rendering_active,
                self.is_session_locked(),
                self.pointer.is_grabbed(),
                self.shortcuts_inhibited_for_keyboard_focus(),
                self.keyboard.pressed_keys().contains(&candidate.keycode),
            )
            .or_else(|| {
                (modifiers != Some(binding_modifiers_for(&self.keyboard.modifier_state())))
                    .then_some("modifiers changed")
            });
        if let Some(reason) = reason {
            tracing::debug!(keycode = ?candidate.keycode, reason, "cancelled a hold binding");
            self.input.cancel_binding_hold();
        }
    }

    pub(crate) fn handle_binding_hold_timeout(&mut self, revision: u64, rendering_active: bool) {
        self.refresh_binding_hold(rendering_active);
        if let Some(action) = self.input.binding_hold_tick(revision) {
            tracing::info!(action = action.log_name(), "hold shortcut matched");
            self.queue_action(action);
        }
    }
}
