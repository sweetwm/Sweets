use smithay::{
    backend::input::{ButtonState, InputTime},
    input::{
        SeatHandler,
        pointer::{
            AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, Focus, GestureHoldBeginEvent,
            GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
            GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
            GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
            RelativeMotionEvent,
        },
    },
    utils::{Logical, Point, Serial},
};
use tracing::debug;

use super::{PointerSuspension, State};
use crate::{desktop::StripGesture, layout::StripAxes};

pub(super) struct StripPanGrab {
    start: GrabStartData<State>,
    gesture: StripGesture,
    axes: StripAxes,
    pub(super) output: String,
}

impl State {
    pub(in crate::protocol) fn strip_pan_active(&self) -> bool {
        self.pointer
            .with_grab(|_, grab| grab.as_any().is::<StripPanGrab>())
            .unwrap_or(false)
    }

    pub(in crate::protocol) fn try_strip_pan_grab(
        &mut self,
        button: u32,
        serial: Serial,
        time: InputTime,
    ) {
        if self.is_session_locked()
            || self.pointer().is_grabbed()
            || self.pointer_interactions_suspended()
            || self.shell.workspace_is_driven()
        {
            debug!(button, "strip pan refused while input is owned");
            return;
        }
        let (location, Some(output)) = self.ipc_pointer_state() else {
            debug!(
                button,
                "strip pan refused without an output under the pointer"
            );
            return;
        };
        // a cancelled swipe can restore the camera, so read the origin after it ends
        self.cancel_compositor_swipe();
        let Some((gesture, axes)) = self.shell.pointer_strip(&output) else {
            debug!(button, %output, "strip pan refused without an available scrolling strip");
            return;
        };
        debug!(button, %output, "started strip pan");
        let grab = StripPanGrab {
            start: GrabStartData {
                focus: None,
                button,
                location,
            },
            gesture,
            axes,
            output,
        };
        self.suspend_pointer_interactions(PointerSuspension::Grab, time);
        self.pointer().set_grab(self, grab, serial, Focus::Clear);
        self.input.arm_click_reveal(None);
        self.forget_border_resize_cursor();
        self.set_cursor_image(CursorImageStatus::Named(CursorIcon::Grabbing));
        self.request_redraw();
    }
}

impl PointerGrab<State> for StripPanGrab {
    fn motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(<State as SeatHandler>::PointerFocus, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        let previous = handle.current_location();
        handle.motion(data, None, event);
        if !data.output_is_powered(&self.output)
            || !data
                .shell
                .pointer_strip(&self.output)
                .is_some_and(|(gesture, _)| gesture.same_lane(self.gesture))
        {
            debug!(output = %self.output, "ended strip pan after losing its strip");
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }
        if event.location == previous {
            return;
        }
        let delta = event.location - self.start.location;
        let (along, _) = self.axes.point((delta.x, delta.y));
        if data.shell.pan_pointer_strip(self.gesture, -along) {
            data.request_redraw();
        }
    }

    fn button(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &ButtonEvent,
    ) {
        if event.state == ButtonState::Pressed {
            data.input.suppress_button(event.button);
        } else if event.button == self.start.button {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn relative_motion(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(<State as SeatHandler>::PointerFocus, Point<f64, Logical>)>,
        _event: &RelativeMotionEvent,
    ) {
    }

    fn axis(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _: AxisFrame,
    ) {
    }

    fn frame(&mut self, _data: &mut State, _handle: &mut PointerInnerHandle<'_, State>) {}

    fn gesture_swipe_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeBeginEvent,
    ) {
    }

    fn gesture_swipe_update(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeUpdateEvent,
    ) {
    }

    fn gesture_swipe_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeEndEvent,
    ) {
    }

    fn gesture_pinch_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchBeginEvent,
    ) {
    }

    fn gesture_pinch_update(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchUpdateEvent,
    ) {
    }

    fn gesture_pinch_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchEndEvent,
    ) {
    }

    fn gesture_hold_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureHoldBeginEvent,
    ) {
    }

    fn gesture_hold_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureHoldEndEvent,
    ) {
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start
    }

    fn unset(&mut self, data: &mut State) {
        if data.input.pointer_button_is_pressed(self.start.button) {
            data.input.suppress_button(self.start.button);
        }
        data.window_grab_ended = true;
        data.set_cursor_image(CursorImageStatus::default_named());
        data.request_redraw();
    }
}
