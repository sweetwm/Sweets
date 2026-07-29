use smithay::{
    delegate_virtual_keyboard_manager, reexports::wayland_server::DisplayHandle,
    wayland::virtual_keyboard::VirtualKeyboardManagerState,
};

use super::{State, security};

pub(super) struct VirtualKeyboardState {
    _manager: VirtualKeyboardManagerState,
}

impl VirtualKeyboardState {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            _manager: VirtualKeyboardManagerState::new::<State, _>(
                display,
                security::client_is_unrestricted,
            ),
        }
    }
}

delegate_virtual_keyboard_manager!(State);
