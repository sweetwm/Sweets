use smithay::{
    backend::input::InputTime,
    input::pointer::{
        GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeEndEvent, PointerHandle,
    },
    utils::{Logical, Point, SERIAL_COUNTER},
};

use super::GestureKind;
use crate::protocol::State;

impl State {
    pub(crate) fn pointer_gesture_pinch_begin(&mut self, fingers: u32, time: InputTime) {
        if !self.prepare_pointer_gesture(time) {
            return;
        }
        let factor = self
            .pointer()
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .map(|surface| self.shell.pinch_factor_for_surface(&surface))
            .unwrap_or(sweets_config::PinchFactor::DEFAULT);
        self.pointer_extensions.gesture = Some(GestureKind::Pinch(factor));
        let pointer = self.pointer();
        pointer.gesture_pinch_begin(
            self,
            &GesturePinchBeginEvent {
                serial: SERIAL_COUNTER.next_serial(),
                time,
                fingers,
            },
        );
    }

    pub(crate) fn pointer_gesture_pinch_update(
        &mut self,
        delta: Point<f64, Logical>,
        scale: f64,
        rotation: f64,
        time: InputTime,
    ) {
        if let Some(GestureKind::Pinch(factor)) = self.pointer_extensions.gesture {
            let Some(scale) = pinch_scale(scale, factor) else {
                self.cancel_pointer_gesture(time);
                return;
            };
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

    pub(crate) fn pointer_gesture_pinch_end(&mut self, cancelled: bool, time: InputTime) {
        if matches!(self.pointer_extensions.gesture, Some(GestureKind::Pinch(_))) {
            self.pointer_extensions.gesture = None;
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

    pub(crate) fn pointer_gesture_hold_begin(&mut self, fingers: u32, time: InputTime) {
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

    pub(crate) fn pointer_gesture_hold_end(&mut self, cancelled: bool, time: InputTime) {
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

    fn prepare_pointer_gesture(&mut self, time: InputTime) -> bool {
        self.update_pointer_focus(time);
        self.cancel_pointer_gesture(time);
        self.pointer_extensions.suspensions.is_active() && self.pointer().current_focus().is_some()
    }

    pub(super) fn begin_pointer_gesture(
        &mut self,
        kind: GestureKind,
        time: InputTime,
        send: impl FnOnce(&mut Self, PointerHandle<Self>),
    ) {
        if self.prepare_pointer_gesture(time) {
            self.pointer_extensions.gesture = Some(kind);
            send(self, self.pointer());
        }
    }

    pub(super) fn take_pointer_gesture(&mut self, kind: GestureKind) -> bool {
        if self.pointer_extensions.gesture == Some(kind) {
            self.pointer_extensions.gesture = None;
            true
        } else {
            false
        }
    }

    pub(in crate::protocol) fn cancel_pointer_gesture(&mut self, time: InputTime) {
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
            GestureKind::Pinch(_) => pointer.gesture_pinch_end(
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

fn pinch_scale(scale: f64, factor: sweets_config::PinchFactor) -> Option<f64> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let scaled = if factor == sweets_config::PinchFactor::DEFAULT {
        scale
    } else {
        scale.powf(factor.as_f64())
    };
    // Wayland encodes scale in signed 24.8 fixed point
    (scaled.is_finite() && scaled >= 1.0 / 256.0 && scaled <= f64::from(i32::MAX) / 256.0)
        .then_some(scaled)
}
