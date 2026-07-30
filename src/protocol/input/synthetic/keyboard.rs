use smithay::{
    reexports::{
        wayland_protocols_misc::zwp_virtual_keyboard_v1::server::{
            zwp_virtual_keyboard_manager_v1::{self, ZwpVirtualKeyboardManagerV1},
            zwp_virtual_keyboard_v1::{self, ZwpVirtualKeyboardV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
            backend::ClientId,
        },
    },
    wayland::virtual_keyboard::{
        VirtualKeyboardManagerGlobalData, VirtualKeyboardManagerState, VirtualKeyboardUserData,
    },
};
use tracing::{debug, trace, warn};

use super::{State, security, virtual_input::ResourceQuota};
use crate::input::InputOrigin;

const VIRTUAL_KEYBOARD_LIMIT: usize = 16;
const VIRTUAL_KEYMAP_BYTES_LIMIT: usize = 1_048_576;

pub(in crate::protocol) struct VirtualKeyboardState {
    _manager: VirtualKeyboardManagerState,
    devices: ResourceQuota,
}

impl VirtualKeyboardState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            _manager: VirtualKeyboardManagerState::new::<State, _>(
                display,
                security::client_is_unrestricted,
            ),
            devices: ResourceQuota::new(VIRTUAL_KEYBOARD_LIMIT),
        }
    }

    fn reserve(&mut self) -> bool {
        self.devices.reserve()
    }

    fn release(&mut self) {
        self.devices.release();
    }
}

impl GlobalDispatch<ZwpVirtualKeyboardManagerV1, VirtualKeyboardManagerGlobalData> for State {
    fn bind(
        state: &mut Self,
        handle: &DisplayHandle,
        client: &Client,
        resource: New<ZwpVirtualKeyboardManagerV1>,
        global_data: &VirtualKeyboardManagerGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        <VirtualKeyboardManagerState as GlobalDispatch<
            ZwpVirtualKeyboardManagerV1,
            VirtualKeyboardManagerGlobalData,
            Self,
        >>::bind(state, handle, client, resource, global_data, data_init);
    }

    fn can_view(client: Client, global_data: &VirtualKeyboardManagerGlobalData) -> bool {
        <VirtualKeyboardManagerState as GlobalDispatch<
            ZwpVirtualKeyboardManagerV1,
            VirtualKeyboardManagerGlobalData,
            Self,
        >>::can_view(client, global_data)
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpVirtualKeyboardManagerV1,
        request: zwp_virtual_keyboard_manager_v1::Request,
        data: &(),
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if matches!(
            &request,
            zwp_virtual_keyboard_manager_v1::Request::CreateVirtualKeyboard { .. }
        ) {
            if !state.virtual_keyboard.reserve() {
                warn!("disconnecting a virtual-keyboard client that exceeded the device limit");
                resource.post_error(
                    0_u32,
                    format!("Sweets permits at most {VIRTUAL_KEYBOARD_LIMIT} virtual keyboards"),
                );
                return;
            }
            debug!(
                active = state.virtual_keyboard.devices.active(),
                "created a trusted virtual keyboard"
            );
        }

        <VirtualKeyboardManagerState as Dispatch<ZwpVirtualKeyboardManagerV1, (), Self>>::request(
            state, client, resource, request, data, handle, data_init,
        );
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, VirtualKeyboardUserData<Self>> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpVirtualKeyboardV1,
        request: zwp_virtual_keyboard_v1::Request,
        data: &VirtualKeyboardUserData<Self>,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwp_virtual_keyboard_v1::Request::Keymap { size, .. } = &request
            && usize::try_from(*size)
                .ok()
                .is_none_or(|size| size > VIRTUAL_KEYMAP_BYTES_LIMIT)
        {
            warn!("disconnecting a virtual-keyboard client that exceeded the keymap limit");
            resource.post_error(
                zwp_virtual_keyboard_v1::Error::NoKeymap,
                format!("virtual keyboard keymap exceeds {VIRTUAL_KEYMAP_BYTES_LIMIT} bytes"),
            );
            return;
        }

        let input_event = matches!(
            &request,
            zwp_virtual_keyboard_v1::Request::Key { .. }
                | zwp_virtual_keyboard_v1::Request::Modifiers { .. }
        );
        if input_event && state.is_session_locked() {
            trace!("suppressed virtual-keyboard input while the session is locked");
            return;
        }
        if matches!(&request, zwp_virtual_keyboard_v1::Request::Key { .. }) {
            state.notify_user_activity(InputOrigin::VirtualKeyboard);
        }

        <VirtualKeyboardManagerState as Dispatch<
            ZwpVirtualKeyboardV1,
            VirtualKeyboardUserData<Self>,
            Self,
        >>::request(state, client, resource, request, data, handle, data_init);
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpVirtualKeyboardV1,
        data: &VirtualKeyboardUserData<Self>,
    ) {
        state.virtual_keyboard.release();
        debug!(
            active = state.virtual_keyboard.devices.active(),
            "removed a trusted virtual keyboard"
        );
        <VirtualKeyboardManagerState as Dispatch<
            ZwpVirtualKeyboardV1,
            VirtualKeyboardUserData<Self>,
            Self,
        >>::destroyed(state, client, resource, data);
    }
}
