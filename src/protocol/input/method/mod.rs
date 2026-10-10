use smithay::{
    input::Seat,
    reexports::{
        wayland_protocols_misc::zwp_input_method_v2::server::zwp_input_method_manager_v2::{
            self, ZwpInputMethodManagerV2,
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New,
            backend::{ClientId, GlobalId},
        },
    },
    wayland::{
        Dispatch2, GlobalData, GlobalDispatch2,
        input_method::{InputMethodKeyboardGrab, InputMethodSeat},
        text_input::{TextInputActivation, TextInputManagerState},
    },
};

use super::{State, security};

mod lifecycle;
mod popup;

impl TextInputActivation for State {}

pub(in crate::protocol) struct InputMethodState {
    _text_input_manager: TextInputManagerState,
    _input_method_manager: GlobalId,
    owner: Option<ClientId>,
    popup: Option<popup::ImePopup>,
    suspensions: lifecycle::InputMethodSuspensions,
    suspended_grab: Option<InputMethodKeyboardGrab>,
    popup_suspended_grab: Option<InputMethodKeyboardGrab>,
}

impl InputMethodState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            _text_input_manager: TextInputManagerState::new::<State>(display),
            _input_method_manager: display
                .create_global::<State, ZwpInputMethodManagerV2, _>(1, InputMethodGlobal),
            owner: None,
            popup: None,
            suspensions: lifecycle::InputMethodSuspensions::default(),
            suspended_grab: None,
            popup_suspended_grab: None,
        }
    }
}

struct InputMethodGlobal;
struct InputMethodManagerData;

impl GlobalDispatch2<ZwpInputMethodManagerV2, State> for InputMethodGlobal {
    fn bind(
        &self,
        _state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwpInputMethodManagerV2>,
        data_init: &mut DataInit<'_, State>,
    ) {
        data_init.init(resource, InputMethodManagerData);
    }

    fn can_view(&self, client: &Client) -> bool {
        security::client_is_unrestricted(client)
    }
}

impl Dispatch2<ZwpInputMethodManagerV2, State> for InputMethodManagerData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        resource: &ZwpInputMethodManagerV2,
        request: zwp_input_method_manager_v2::Request,
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let (request, becoming_owner) = match request {
            zwp_input_method_manager_v2::Request::GetInputMethod { seat, input_method } => {
                let Some(seat_handle) = Seat::<State>::from_resource(&seat) else {
                    data_init.post_error(
                        input_method,
                        0_u32,
                        "input method references an unknown seat",
                    );
                    return;
                };
                let becoming_owner =
                    seat_handle == state.seat && !seat_handle.input_method().has_instance();
                (
                    zwp_input_method_manager_v2::Request::GetInputMethod { seat, input_method },
                    becoming_owner,
                )
            }
            zwp_input_method_manager_v2::Request::Destroy => {
                (zwp_input_method_manager_v2::Request::Destroy, false)
            }
            _ => {
                crate::protocol::unhandled::request(resource);
                return;
            }
        };
        GlobalData.request(state, client, resource, request, display, data_init);
        if becoming_owner && state.seat.input_method().has_instance() {
            state.input_method.owner = Some(client.id());
            state.virtual_keyboard.advance_focus_epoch();
        }
    }
}

impl State {
    pub(in crate::protocol) fn client_is_input_method(&self, client: &Client) -> bool {
        self.input_method.owner.as_ref() == Some(&client.id())
            && self.seat.input_method().has_instance()
    }
}
