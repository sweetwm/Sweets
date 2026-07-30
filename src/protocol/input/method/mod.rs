use smithay::{
    delegate_input_method_manager, delegate_text_input_manager,
    reexports::wayland_server::DisplayHandle,
    wayland::{
        input_method::{InputMethodKeyboardGrab, InputMethodManagerState},
        text_input::TextInputManagerState,
    },
};

use super::{State, security};

mod lifecycle;
mod popup;

pub(in crate::protocol) struct InputMethodState {
    _text_input_manager: TextInputManagerState,
    _input_method_manager: InputMethodManagerState,
    popup: Option<popup::ImePopup>,
    suspensions: lifecycle::InputMethodSuspensions,
    suspended_grab: Option<InputMethodKeyboardGrab>,
    popup_suspended_grab: Option<InputMethodKeyboardGrab>,
}

impl InputMethodState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            _text_input_manager: TextInputManagerState::new::<State>(display),
            _input_method_manager: InputMethodManagerState::new::<State, _>(
                display,
                security::client_is_unrestricted,
            ),
            popup: None,
            suspensions: lifecycle::InputMethodSuspensions::default(),
            suspended_grab: None,
            popup_suspended_grab: None,
        }
    }
}

delegate_input_method_manager!(State);
delegate_text_input_manager!(State);
