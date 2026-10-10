use smithay::{
    utils::SERIAL_COUNTER,
    wayland::{
        input_method::{InputMethodKeyboardGrab, InputMethodSeat},
        text_input::TextInputSeat,
    },
};
use tracing::debug;

use super::super::State;

#[derive(Clone, Copy)]
pub(in crate::protocol) enum InputMethodSuspension {
    NativeSession,
    SessionLock,
}

#[derive(Default)]
pub(in crate::protocol) struct InputMethodSuspensions {
    native_session: bool,
    session_lock: bool,
}

impl InputMethodSuspensions {
    fn suspend(&mut self, reason: InputMethodSuspension) -> bool {
        let was_active = !self.suspended();
        match reason {
            InputMethodSuspension::NativeSession => self.native_session = true,
            InputMethodSuspension::SessionLock => self.session_lock = true,
        }
        was_active && self.suspended()
    }

    fn resume(&mut self, reason: InputMethodSuspension) -> bool {
        let was_suspended = self.suspended();
        match reason {
            InputMethodSuspension::NativeSession => self.native_session = false,
            InputMethodSuspension::SessionLock => self.session_lock = false,
        }
        was_suspended && !self.suspended()
    }

    pub(in crate::protocol) fn suspended(&self) -> bool {
        self.native_session || self.session_lock
    }
}

impl State {
    pub(crate) fn input_method_is_suspended(&self) -> bool {
        self.input_method.suspensions.suspended()
    }

    pub(crate) fn input_method_keyboard_grab_active(&self) -> bool {
        self.active_input_method_grab().is_some()
    }

    pub(crate) fn suspend_native_input_method(&mut self) {
        self.suspend_input_method(InputMethodSuspension::NativeSession);
    }

    pub(crate) fn resume_native_input_method(&mut self) {
        self.resume_input_method(InputMethodSuspension::NativeSession);
    }

    pub(crate) fn shutdown_input_method(&mut self) {
        self.suspend_input_method(InputMethodSuspension::NativeSession);
    }

    pub(crate) fn enforce_input_method_suspension(&mut self) {
        if !self.input_method.suspensions.suspended() {
            return;
        }
        self.suspend_active_input_method_grab();
        if self.input_method.suspensions.native_session {
            let keyboard = self.keyboard.clone();
            if keyboard.current_focus().is_some() {
                self.remember_current_keyboard_layout();
                self.restore_physical_keyboard_after_virtual("input-method-suspension");
                keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
            }
        }
        self.clear_text_input_focus();
        self.clear_input_method_popup();
    }

    pub(in crate::protocol) fn suspend_session_lock_input_method(&mut self) {
        self.suspend_input_method(InputMethodSuspension::SessionLock);
    }

    pub(in crate::protocol) fn resume_session_lock_input_method(&mut self) {
        self.resume_input_method(InputMethodSuspension::SessionLock);
    }

    pub(in crate::protocol) fn clear_text_input_focus(&self) {
        let text_input = self.seat.text_input();
        text_input.leave();
        text_input.set_focus(None);
    }

    pub(in crate::protocol) fn suspend_input_method_for_popup_grab(&mut self) {
        let Some(grab) = self.active_input_method_grab() else {
            return;
        };
        self.input_method.popup_suspended_grab = Some(grab);
        let keyboard = self.keyboard.clone();
        keyboard.unset_grab(self);
    }

    pub(in crate::protocol) fn resume_input_method_after_popup_grab(&mut self) {
        let Some(grab) = self.input_method.popup_suspended_grab.take() else {
            return;
        };
        if self.input_method.suspensions.suspended() {
            self.input_method.suspended_grab = Some(grab);
            return;
        }
        if self.seat.input_method().keyboard_grabbed() {
            let keyboard = self.keyboard.clone();
            keyboard.set_grab(self, grab, SERIAL_COUNTER.next_serial());
        }
    }

    fn suspend_input_method(&mut self, reason: InputMethodSuspension) {
        if !self.input_method.suspensions.suspend(reason) {
            return;
        }
        self.suspend_active_input_method_grab();
        let keyboard = self.keyboard.clone();
        self.remember_current_keyboard_layout();
        self.restore_physical_keyboard_after_virtual("input-method-suspension");
        keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        self.clear_text_input_focus();
        self.clear_input_method_popup();
    }

    fn resume_input_method(&mut self, reason: InputMethodSuspension) {
        if !self.input_method.suspensions.resume(reason) {
            return;
        }
        if let Some(grab) = self.input_method.suspended_grab.take()
            && self.seat.input_method().keyboard_grabbed()
        {
            let keyboard = self.keyboard.clone();
            keyboard.set_grab(self, grab, SERIAL_COUNTER.next_serial());
        }
        self.repair_keyboard_focus();
    }

    fn suspend_active_input_method_grab(&mut self) {
        let Some(grab) = self.active_input_method_grab() else {
            return;
        };
        self.input_method.suspended_grab = Some(grab);
        let keyboard = self.keyboard.clone();
        keyboard.unset_grab(self);
        debug!("suspended input-method keyboard grab");
    }

    fn active_input_method_grab(&self) -> Option<InputMethodKeyboardGrab> {
        self.keyboard
            .with_grab(|_, grab| grab.downcast_ref::<InputMethodKeyboardGrab>().cloned())
            .flatten()
    }

    pub(in crate::protocol) fn clear_input_method_popup(&mut self) {
        let Some(popup) = self.input_method.popup.take() else {
            return;
        };
        self.leave_surface_outputs(popup.surface.wl_surface());
        self.redraw_requested = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{InputMethodSuspension, InputMethodSuspensions};

    #[test]
    fn input_method_suspensions_compose_without_early_resume() {
        let mut suspensions = InputMethodSuspensions::default();

        assert!(suspensions.suspend(InputMethodSuspension::SessionLock));
        assert!(!suspensions.suspend(InputMethodSuspension::NativeSession));
        assert!(!suspensions.resume(InputMethodSuspension::SessionLock));
        assert!(suspensions.suspended());
        assert!(suspensions.resume(InputMethodSuspension::NativeSession));
        assert!(!suspensions.suspended());
    }
}
