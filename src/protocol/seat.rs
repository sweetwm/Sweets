use smithay::{
    delegate_data_device, delegate_seat,
    input::{Seat, SeatHandler, SeatState, pointer::CursorImageStatus},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::selection::{
        SelectionHandler,
        data_device::{
            DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
        },
        primary_selection::set_primary_focus,
    },
};

use super::State;

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = (!self.is_session_locked())
            .then(|| focused.and_then(Resource::client))
            .flatten();
        set_data_device_focus(&self.display_handle, seat, client.clone());
        set_primary_focus(&self.display_handle, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.set_cursor_image(image);
    }
}

impl SelectionHandler for State {
    type SelectionUserData = ();
}

impl WaylandDndGrabHandler for State {}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device
    }
}

delegate_data_device!(State);
delegate_seat!(State);
