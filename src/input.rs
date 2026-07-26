use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, Event, InputBackend, InputEvent, KeyState,
        KeyboardKeyEvent, Keycode, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    input::{
        keyboard::FilterResult,
        pointer::{AxisFrame, CursorImageStatus},
    },
    reexports::wayland_server::{Resource, backend::ObjectId},
    utils::{Logical, Point, SERIAL_COUNTER, Serial},
};
use tracing::{info, trace};

use crate::protocol::State;

mod bindings;

pub(crate) use bindings::Action;
use bindings::ShortcutState;

pub(crate) struct InputState {
    shortcuts: ShortcutState,
    recent_serials: VecDeque<(Serial, ObjectId, Instant)>,
    pub(crate) pointer_location: Point<f64, Logical>,
    pub(crate) cursor_image: CursorImageStatus,
}

const RECENT_INPUT_SERIAL_LIMIT: usize = 32;
const RECENT_INPUT_SERIAL_AGE: Duration = Duration::from_secs(10);

impl InputState {
    pub(crate) fn new(config: &sweets_config::Config) -> Self {
        Self {
            shortcuts: ShortcutState::new(config),
            recent_serials: VecDeque::with_capacity(RECENT_INPUT_SERIAL_LIMIT),
            pointer_location: (0.0, 0.0).into(),
            cursor_image: CursorImageStatus::default_named(),
        }
    }

    pub(crate) fn record_serial(&mut self, serial: Serial, focus: ObjectId) {
        if self.recent_serials.len() == RECENT_INPUT_SERIAL_LIMIT {
            self.recent_serials.pop_front();
        }
        self.recent_serials
            .push_back((serial, focus, Instant::now()));
    }

    pub(crate) fn recognizes_serial(&self, serial: Serial, root: &ObjectId) -> bool {
        self.recent_serials.iter().any(|(known, focus, created)| {
            *known == serial
                && created.elapsed() <= RECENT_INPUT_SERIAL_AGE
                && focus.same_client_as(root)
        })
    }

    pub(crate) fn replace_bindings(&mut self, config: &sweets_config::Config) {
        self.shortcuts.replace_bindings(config);
    }

    pub(crate) fn clear_suppressed_keys(&mut self) {
        self.shortcuts.clear_suppressed_keys();
    }

    fn filter_shortcut(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &smithay::input::keyboard::ModifiersState,
        keysym: smithay::input::keyboard::KeysymHandle<'_>,
    ) -> FilterResult<Option<Action>> {
        self.shortcuts.filter(keycode, key_state, modifiers, keysym)
    }
}

pub(crate) fn handle_event<I: InputBackend>(
    state: &mut State,
    event: InputEvent<I>,
) -> Option<Action> {
    match event {
        InputEvent::Keyboard { event } => handle_keyboard_event::<I>(state, event),
        InputEvent::PointerMotion { event } => {
            state.pointer_motion_relative(event.delta(), event.time_msec());
            None
        }
        InputEvent::PointerMotionAbsolute { event } => {
            if let Some((origin, size)) = state.pointer_absolute_space() {
                let location = event.position_transformed(size) + origin.to_f64();
                state.pointer_motion_absolute(location, event.time_msec());
            }
            None
        }
        InputEvent::PointerButton { event } => {
            state.pointer_button(event.button_code(), event.state(), event.time_msec());
            None
        }
        InputEvent::PointerAxis { event } => {
            state.pointer_axis(axis_frame::<I>(&event));
            None
        }
        _ => None,
    }
}

fn axis_frame<I: InputBackend>(event: &I::PointerAxisEvent) -> AxisFrame {
    let mut frame = AxisFrame::new(event.time_msec()).source(event.source());
    for axis in [Axis::Horizontal, Axis::Vertical] {
        frame = frame.relative_direction(axis, event.relative_direction(axis));
        let amount_v120 = event.amount_v120(axis);
        let amount = event
            .amount(axis)
            .or_else(|| amount_v120.map(|amount| amount * 15.0 / 120.0));
        if let Some(amount) = amount {
            frame = frame.value(axis, amount);
        }
        if let Some(amount) = amount_v120 {
            frame = frame.v120(axis, amount.round() as i32);
        }
        if event.source() == AxisSource::Finger && event.amount(axis) == Some(0.0) {
            frame = frame.stop(axis);
        }
    }
    frame
}

fn handle_keyboard_event<I: InputBackend>(
    state: &mut State,
    event: I::KeyboardKeyEvent,
) -> Option<Action> {
    let keycode = event.key_code();
    let key_state = event.state();
    let time = event.time_msec();
    let keyboard = state.keyboard();
    let serial = SERIAL_COUNTER.next_serial();
    if let Some(focus) = keyboard.current_focus() {
        state.input_state().record_serial(serial, focus.id());
    }

    trace!(
        ?keycode,
        ?key_state,
        pressed_keys = event.count(),
        "keyboard key"
    );

    let action = keyboard
        .input(
            state,
            keycode,
            key_state,
            serial,
            time,
            move |state, modifiers, keysym| {
                state
                    .input_state()
                    .filter_shortcut(keycode, key_state, modifiers, keysym)
            },
        )
        .flatten();
    if let Some(action) = &action {
        info!(action = action.log_name(), "shortcut matched");
    }
    action
}
