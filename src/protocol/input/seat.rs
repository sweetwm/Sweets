use smithay::{
    backend::input::TabletToolDescriptor,
    delegate_data_device, delegate_seat,
    input::{
        Seat, SeatHandler, SeatState,
        dnd::{GrabType, Source},
        keyboard::LedState,
        pointer::CursorImageStatus,
    },
    reexports::wayland_server::protocol::wl_data_device_manager::DndAction as WlDndAction,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::Serial,
    wayland::selection::{
        SelectionHandler,
        data_device::{
            DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
        },
        primary_selection::set_primary_focus,
    },
    wayland::tablet_manager::TabletSeatHandler,
};

use super::{KeyboardFocusTarget, State};

impl SeatHandler for State {
    type KeyboardFocus = KeyboardFocusTarget;
    type PointerFocus = KeyboardFocusTarget;
    type TouchFocus = KeyboardFocusTarget;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&KeyboardFocusTarget>) {
        let client = (!self.is_session_locked())
            .then(|| {
                focused
                    .and_then(KeyboardFocusTarget::wl_surface_owned)
                    .and_then(|surface| surface.client())
            })
            .flatten();
        set_data_device_focus(&self.display_handle, seat, client.clone());
        set_primary_focus(&self.display_handle, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.set_cursor_image(image);
    }

    fn led_state_changed(&mut self, _seat: &Seat<Self>, led_state: LedState) {
        self.pending_keyboard_leds = Some(led_state);
    }
}

impl SelectionHandler for State {
    type SelectionUserData = ();
}

impl TabletSeatHandler for State {
    fn tablet_tool_image(&mut self, _tool: &TabletToolDescriptor, _image: CursorImageStatus) {
        // Tablet input is not advertised yet. Cursor-shape dispatch still
        // requires this capability boundary for tablet-shape resources.
    }
}

impl WaylandDndGrabHandler for State {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        grab_type: GrabType,
    ) {
        self.start_dnd(source, icon, seat, serial, grab_type);
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device
    }

    fn action_choice(&mut self, available: WlDndAction, preferred: WlDndAction) -> WlDndAction {
        let chosen = super::dnd::choose_dnd_action(available, preferred);
        self.record_dnd_action(chosen);
        tracing::debug!(
            ?available,
            ?preferred,
            ?chosen,
            "negotiated drag-and-drop action"
        );
        chosen
    }
}

delegate_data_device!(State);
delegate_seat!(State);
