use smithay::{
    input::{
        Seat,
        pointer::{
            AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent,
            GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
            GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, MotionEvent,
            PointerTarget, RelativeMotionEvent,
        },
        touch::{
            DownEvent, MotionEvent as TouchMotionEvent, OrientationEvent, ShapeEvent, TouchTarget,
            UpEvent,
        },
    },
    utils::Serial,
};

use crate::protocol::KeyboardFocusTarget;

use super::super::super::RuntimeState;

// This seat only provides Smithay with physical implicit-grab evidence for an
// X11-origin XDND operation. Its pointer target must never forward ordinary
// input a second time; the real Sweets seat already delivered those events.
impl PointerTarget<RuntimeState> for KeyboardFocusTarget {
    fn enter(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &MotionEvent) {}
    fn motion(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &MotionEvent) {}
    fn relative_motion(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &RelativeMotionEvent,
    ) {
    }
    fn button(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &ButtonEvent) {}
    fn axis(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: AxisFrame) {}
    fn frame(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState) {}
    fn gesture_swipe_begin(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GestureSwipeBeginEvent,
    ) {
    }
    fn gesture_swipe_update(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GestureSwipeUpdateEvent,
    ) {
    }
    fn gesture_swipe_end(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GestureSwipeEndEvent,
    ) {
    }
    fn gesture_pinch_begin(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GesturePinchBeginEvent,
    ) {
    }
    fn gesture_pinch_update(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GesturePinchUpdateEvent,
    ) {
    }
    fn gesture_pinch_end(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GesturePinchEndEvent,
    ) {
    }
    fn gesture_hold_begin(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GestureHoldBeginEvent,
    ) {
    }
    fn gesture_hold_end(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &GestureHoldEndEvent,
    ) {
    }
    fn leave(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: Serial, _: u32) {}
}

impl TouchTarget<RuntimeState> for KeyboardFocusTarget {
    fn down(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &DownEvent, _: Serial) {}
    fn up(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &UpEvent, _: Serial) {}
    fn motion(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &TouchMotionEvent,
        _: Serial,
    ) {
    }
    fn frame(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: Serial) {}
    fn cancel(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: Serial) {}
    fn shape(&self, _: &Seat<RuntimeState>, _: &mut RuntimeState, _: &ShapeEvent, _: Serial) {}
    fn orientation(
        &self,
        _: &Seat<RuntimeState>,
        _: &mut RuntimeState,
        _: &OrientationEvent,
        _: Serial,
    ) {
    }
}
