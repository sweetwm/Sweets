use smithay::{
    input::pointer::{
        GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
        GestureSwipeUpdateEvent, PointerHandle,
    },
    utils::{Logical, Point, SERIAL_COUNTER},
};

use super::GestureKind;
use crate::protocol::State;

impl State {
    pub(crate) fn pointer_gesture_swipe_begin(&mut self, fingers: u32, time: u32) {
        self.begin_pointer_gesture(GestureKind::Swipe, time, |state, pointer| {
            pointer.gesture_swipe_begin(
                state,
                &GestureSwipeBeginEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    fingers,
                },
            );
        });
    }

    pub(crate) fn pointer_gesture_swipe_update(&mut self, delta: Point<f64, Logical>, time: u32) {
        if self.pointer_extensions.gesture == Some(GestureKind::Swipe) {
            let pointer = self.pointer();
            pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
        }
    }

    pub(crate) fn pointer_gesture_swipe_end(&mut self, cancelled: bool, time: u32) {
        if self.take_pointer_gesture(GestureKind::Swipe) {
            let pointer = self.pointer();
            pointer.gesture_swipe_end(
                self,
                &GestureSwipeEndEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    cancelled,
                },
            );
        }
    }

    pub(crate) fn pointer_gesture_pinch_begin(&mut self, fingers: u32, time: u32) {
        self.begin_pointer_gesture(GestureKind::Pinch, time, |state, pointer| {
            pointer.gesture_pinch_begin(
                state,
                &GesturePinchBeginEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    fingers,
                },
            );
        });
    }

    pub(crate) fn pointer_gesture_pinch_update(
        &mut self,
        delta: Point<f64, Logical>,
        scale: f64,
        rotation: f64,
        time: u32,
    ) {
        if self.pointer_extensions.gesture == Some(GestureKind::Pinch) {
            let pointer = self.pointer();
            pointer.gesture_pinch_update(
                self,
                &GesturePinchUpdateEvent {
                    time,
                    delta,
                    scale,
                    rotation,
                },
            );
        }
    }

    pub(crate) fn pointer_gesture_pinch_end(&mut self, cancelled: bool, time: u32) {
        if self.take_pointer_gesture(GestureKind::Pinch) {
            let pointer = self.pointer();
            pointer.gesture_pinch_end(
                self,
                &GesturePinchEndEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    cancelled,
                },
            );
        }
    }

    pub(crate) fn pointer_gesture_hold_begin(&mut self, fingers: u32, time: u32) {
        self.begin_pointer_gesture(GestureKind::Hold, time, |state, pointer| {
            pointer.gesture_hold_begin(
                state,
                &GestureHoldBeginEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    fingers,
                },
            );
        });
    }

    pub(crate) fn pointer_gesture_hold_end(&mut self, cancelled: bool, time: u32) {
        if self.take_pointer_gesture(GestureKind::Hold) {
            let pointer = self.pointer();
            pointer.gesture_hold_end(
                self,
                &GestureHoldEndEvent {
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                    cancelled,
                },
            );
        }
    }

    fn begin_pointer_gesture(
        &mut self,
        kind: GestureKind,
        time: u32,
        send: impl FnOnce(&mut Self, PointerHandle<Self>),
    ) {
        self.update_pointer_focus(time);
        self.cancel_pointer_gesture(time);
        if !self.pointer_extensions.suspensions.is_active()
            || self.pointer().current_focus().is_none()
        {
            return;
        }
        self.pointer_extensions.gesture = Some(kind);
        send(self, self.pointer());
    }

    fn take_pointer_gesture(&mut self, kind: GestureKind) -> bool {
        if self.pointer_extensions.gesture == Some(kind) {
            self.pointer_extensions.gesture = None;
            true
        } else {
            false
        }
    }

    pub(in crate::protocol) fn cancel_pointer_gesture(&mut self, time: u32) {
        let Some(kind) = self.pointer_extensions.gesture.take() else {
            return;
        };
        let pointer = self.pointer();
        let serial = SERIAL_COUNTER.next_serial();
        match kind {
            GestureKind::Swipe => pointer.gesture_swipe_end(
                self,
                &GestureSwipeEndEvent {
                    serial,
                    time,
                    cancelled: true,
                },
            ),
            GestureKind::Pinch => pointer.gesture_pinch_end(
                self,
                &GesturePinchEndEvent {
                    serial,
                    time,
                    cancelled: true,
                },
            ),
            GestureKind::Hold => pointer.gesture_hold_end(
                self,
                &GestureHoldEndEvent {
                    serial,
                    time,
                    cancelled: true,
                },
            ),
        }
    }
}
