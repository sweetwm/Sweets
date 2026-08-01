mod focus;

use smithay::{
    backend::input::ButtonState,
    input::{
        dnd::{DndGrabHandler, DndTarget},
        pointer::{ButtonEvent, MotionEvent},
    },
    reexports::wayland_server::Resource,
    utils::SERIAL_COUNTER,
    wayland::seat::WaylandFocus,
};
use tracing::{debug, trace};

use super::RuntimeState;

impl RuntimeState {
    pub(crate) fn sync_xdnd_pointer_bridge(&mut self) {
        let snapshot = self.compositor.xdnd_pointer_snapshot();
        if !snapshot.enabled {
            self.cancel_xdnd_pointer_bridge();
            return;
        }
        if self.xwm_buttons_blocked {
            if snapshot.buttons.is_empty() {
                self.xwm_buttons_blocked = false;
            } else {
                return;
            }
        }

        let pointer = self.xwm_dnd_pointer.clone();
        pointer.motion(
            self,
            snapshot.focus,
            &MotionEvent {
                location: snapshot.location,
                serial: SERIAL_COUNTER.next_serial(),
                time: snapshot.time,
            },
        );

        let released = self
            .xwm_pressed_buttons
            .iter()
            .copied()
            .filter(|button| !snapshot.buttons.contains(button))
            .collect::<Vec<_>>();
        let pressed = snapshot
            .buttons
            .iter()
            .copied()
            .filter(|button| !self.xwm_pressed_buttons.contains(button))
            .collect::<Vec<_>>();
        for (button, state) in released
            .into_iter()
            .map(|button| (button, ButtonState::Released))
            .chain(
                pressed
                    .into_iter()
                    .map(|button| (button, ButtonState::Pressed)),
            )
        {
            pointer.button(
                self,
                &ButtonEvent {
                    button,
                    state,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: snapshot.time,
                },
            );
        }
        pointer.frame(self);
        self.xwm_pressed_buttons = snapshot.buttons;
    }

    pub(crate) fn cancel_xdnd_pointer_bridge(&mut self) {
        let pointer = self.xwm_dnd_pointer.clone();
        if !pointer.is_grabbed()
            && pointer.current_focus().is_none()
            && self.xwm_pressed_buttons.is_empty()
        {
            return;
        }
        if pointer.is_grabbed() {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), 0);
        }
        self.xwm_buttons_blocked = !self.xwm_pressed_buttons.is_empty();
        self.xwm_pressed_buttons.clear();
        pointer.motion(
            self,
            None,
            &MotionEvent {
                location: self.compositor.xdnd_pointer_snapshot().location,
                serial: SERIAL_COUNTER.next_serial(),
                time: 0,
            },
        );
        pointer.frame(self);
    }
}

impl DndGrabHandler for RuntimeState {
    fn dropped(
        &mut self,
        target: Option<DndTarget<'_, Self>>,
        validated: bool,
        _seat: smithay::input::Seat<Self>,
        location: smithay::utils::Point<f64, smithay::utils::Logical>,
    ) {
        trace!(
            validated,
            target = ?target
                .map(DndTarget::into_inner)
                .and_then(WaylandFocus::wl_surface)
                .map(|surface| surface.id()),
            x = location.x,
            y = location.y,
            "finished X11-origin XDND drop"
        );
    }

    fn cancelled(
        &mut self,
        _seat: smithay::input::Seat<Self>,
        location: smithay::utils::Point<f64, smithay::utils::Logical>,
    ) {
        debug!(
            x = location.x,
            y = location.y,
            "cancelled X11-origin XDND grab"
        );
    }
}
