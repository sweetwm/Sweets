use smithay::{
    backend::input::ButtonState,
    input::{
        SeatHandler,
        pointer::{
            AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent,
            GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
            GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
            MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
        },
    },
    utils::{IsAlive, Logical, Point},
};
use tracing::trace;

use super::WindowGrab;
use crate::protocol::State;

impl PointerGrab<State> for WindowGrab {
    fn motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(<State as SeatHandler>::PointerFocus, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        if !self.surface.alive() {
            data.window_grab_cancelled = true;
            handle.unset_grab(self, data, event.serial, event.time, true);
            return;
        }
        let (point, delta) = match self.point_map {
            super::WindowPointMap::Desktop => (
                (event.location.x, event.location.y).into(),
                event.location - self.start_data.location,
            ),
            super::WindowPointMap::Overview { anchor } => {
                let Some(point) = data.shell.overview_move_point(event.location) else {
                    data.shell.clear_overview_insert_hint();
                    data.redraw_requested = true;
                    return;
                };
                (point, Point::from(point.location) - anchor)
            }
        };
        let delta = (delta.x.round() as i32, delta.y.round() as i32);
        if data
            .shell
            .update_window_grab(&mut self.target, self.kind, delta, point)
        {
            data.redraw_requested = true;
            trace!(?self.kind, ?delta, "updated window grab");
        }
    }

    fn relative_motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(<State as SeatHandler>::PointerFocus, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, None, event);
    }

    fn button(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &ButtonEvent,
    ) {
        if self.forward_buttons {
            handle.button(data, event);
        } else if event.button != self.start_data.button && event.state == ButtonState::Pressed {
            data.input.suppress_button(event.button);
            if self.kind == crate::desktop::GrabKind::Move
                && event.button == super::BTN_RIGHT
                && matches!(self.point_map, super::WindowPointMap::Desktop)
            {
                let point = data.input.pointer_location;
                if data
                    .shell
                    .toggle_window_move_placement(&mut self.target, (point.x, point.y).into())
                {
                    data.redraw_requested = true;
                }
            }
        }
        if event.button == self.start_data.button && event.state == ButtonState::Released {
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn axis(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        details: AxisFrame,
    ) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut State, handle: &mut PointerInnerHandle<'_, State>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(data, event);
    }

    fn gesture_swipe_update(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(data, event);
    }

    fn gesture_swipe_end(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(data, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(data, event);
    }

    fn gesture_pinch_update(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(data, event);
    }

    fn gesture_pinch_end(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(data, event);
    }

    fn gesture_hold_begin(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(data, event);
    }

    fn gesture_hold_end(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(data, event);
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start_data
    }

    fn unset(&mut self, data: &mut State) {
        data.clear_drag_scroll();
        if data.window_grab_cancelled && !self.forward_buttons {
            data.input.suppress_button(self.start_data.button);
        }
        let point = data.input.pointer_location;
        let mapped = match self.point_map {
            super::WindowPointMap::Desktop => Some((point.x, point.y).into()),
            super::WindowPointMap::Overview { .. } => data
                .surface_under(point)
                .is_none()
                .then(|| data.shell.overview_move_point(point))
                .flatten(),
        };
        if std::mem::take(&mut data.window_grab_cancelled) || mapped.is_none() {
            data.shell.cancel_window_grab_state(&self.target, self.kind);
        } else if let Some(point) = mapped {
            if data.shell.overview_scrolling()
                && let super::WindowPointMap::Overview { anchor } = self.point_map
            {
                let delta = Point::from(point.location) - anchor;
                data.shell.update_window_grab(
                    &mut self.target,
                    self.kind,
                    (delta.x.round() as i32, delta.y.round() as i32),
                    point,
                );
            }
            let finish = data
                .shell
                .finish_window_grab(&self.target, self.kind, point);
            data.apply_keyboard_focus(finish.focus);
            if finish.topology_changed {
                data.sync_workspace_protocol();
                data.sync_foreign_toplevel_protocol();
            }
        }
        if matches!(self.point_map, super::WindowPointMap::Overview { .. }) {
            data.shell.end_overview_move();
        }
        data.sync_surface_output_membership();
        data.window_grab_ended = true;
        data.set_cursor_image(smithay::input::pointer::CursorImageStatus::default_named());
        data.redraw_requested = true;
    }
}
