use std::time::Duration;

use tracing::{debug, trace};

use super::State;
use crate::input::{BindingRepeatCancel, BindingRepeatTimerUpdate, RepeatTick};

impl State {
    /// cancels a modifier tap when a transition can hide its matching release
    pub(crate) fn refresh_tap_candidate(&mut self, rendering_active: bool) {
        let Some(candidate) = self.input.tap_candidate() else {
            return;
        };
        let reason = candidate.cancel_reason(
            rendering_active,
            self.is_session_locked(),
            self.pointer.is_grabbed(),
            self.shortcuts_inhibited_for_keyboard_focus(),
            self.keyboard.pressed_keys().contains(&candidate.keycode),
        );
        if let Some(reason) = reason {
            debug!(?candidate.keycode, reason, "cancelled a release binding candidate");
            self.input.cancel_tap_candidate();
        }
    }

    /// re-checks, once per event loop turn, that a held binding may still
    /// repeat. A repeat ends on the release and this catches every state in
    /// which that release may never arrive
    pub(crate) fn refresh_binding_repeat(&mut self, rendering_active: bool) {
        let Some(held) = self.input.held_binding_repeat() else {
            return;
        };
        let reason = if !rendering_active {
            Some(BindingRepeatCancel::SessionPaused)
        } else if self.is_session_locked() != held.locked {
            Some(BindingRepeatCancel::SessionLockChanged)
        } else if self.pointer.is_grabbed() {
            Some(BindingRepeatCancel::PointerGrab)
        } else if !held.allows_inhibited && self.shortcuts_inhibited_for_keyboard_focus() {
            Some(BindingRepeatCancel::ShortcutsInhibited)
        } else if !self.keyboard.pressed_keys().contains(&held.keycode) {
            Some(BindingRepeatCancel::KeyNotHeld)
        } else {
            None
        };
        if let Some(reason) = reason {
            self.input.cancel_binding_repeat(reason);
        }
    }

    pub(crate) fn take_binding_repeat_timer_update(&mut self) -> BindingRepeatTimerUpdate {
        self.input.take_binding_repeat_timer_update()
    }

    /// one repeat registration fired. Returns the delay to the next tick
    pub(crate) fn handle_binding_repeat_tick(&mut self, revision: u64) -> Option<Duration> {
        match self.input.binding_repeat_tick(revision) {
            RepeatTick::Stale => None,
            RepeatTick::Continue(interval, dispatched) => {
                if let Some(dispatched) = dispatched {
                    trace!(
                        action = dispatched.action.log_name(),
                        "repeated a held binding"
                    );
                    self.queue_action(dispatched);
                }
                Some(interval)
            }
        }
    }
}
