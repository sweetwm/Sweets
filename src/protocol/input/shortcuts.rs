use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
    KeyboardShortcutsInhibitorSeat,
};
use tracing::debug;

use super::State;

impl State {
    pub(crate) fn shortcuts_inhibited_for_keyboard_focus(&self) -> bool {
        if self.is_session_locked() {
            return false;
        }
        self.keyboard
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .and_then(|focus| self.seat.keyboard_shortcuts_inhibitor_for_surface(&focus))
            .is_some_and(|inhibitor| inhibitor.is_active())
    }

    pub(crate) fn toggle_shortcuts_inhibit(&mut self) {
        if self.is_session_locked() {
            return;
        }
        let Some(inhibitor) = self
            .keyboard
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .and_then(|focus| self.seat.keyboard_shortcuts_inhibitor_for_surface(&focus))
        else {
            return;
        };
        if inhibitor.is_active() {
            inhibitor.inactivate();
            debug!("disabled keyboard-shortcut inhibition for the focused surface");
        } else if !self.shell.shortcuts_inhibit_allowed(inhibitor.wl_surface()) {
            debug!("window rule refused keyboard-shortcut inhibition for the focused surface");
        } else {
            self.input.cancel_pending_shortcut_sequence();
            self.input.cancel_binding_hold();
            inhibitor.activate();
            debug!("enabled keyboard-shortcut inhibition for the focused surface");
        }
    }
}

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.keyboard_shortcuts_inhibit
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        if !self.shell.shortcuts_inhibit_allowed(inhibitor.wl_surface()) {
            // tell the client its request was seen and declined rather than
            // leaving it waiting for an `active` that never arrives
            inhibitor.inactivate();
            debug!("window rule refused a keyboard-shortcut inhibitor");
            return;
        }
        if self
            .keyboard
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .is_some_and(|focus| focus == *inhibitor.wl_surface())
        {
            self.input.cancel_pending_shortcut_sequence();
            self.input.cancel_binding_hold();
        }
        inhibitor.activate();
        debug!("activated a keyboard-shortcut inhibitor");
    }

    fn inhibitor_destroyed(&mut self, _inhibitor: KeyboardShortcutsInhibitor) {
        debug!("removed a keyboard-shortcut inhibitor");
    }
}
