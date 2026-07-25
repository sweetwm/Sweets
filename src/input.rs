use std::collections::{HashSet, VecDeque};

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, Event, InputBackend, InputEvent, KeyState,
        KeyboardKeyEvent, Keycode, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    input::{
        keyboard::{FilterResult, Keysym, KeysymHandle, ModifiersState},
        pointer::{AxisFrame, CursorImageStatus},
    },
    reexports::wayland_server::{Resource, backend::ObjectId},
    utils::{Logical, Point, SERIAL_COUNTER, Serial},
};
use tracing::{info, trace};

use crate::protocol::State;

#[derive(Debug)]
pub(crate) enum Action {
    LaunchTerminal,
    Quit,
}

pub(crate) struct InputState {
    suppressed_keys: HashSet<Keycode>,
    recent_serials: VecDeque<(Serial, ObjectId)>,
    pub(crate) pointer_location: Point<f64, Logical>,
    pub(crate) cursor_image: CursorImageStatus,
}

const RECENT_INPUT_SERIAL_LIMIT: usize = 32;

impl Default for InputState {
    fn default() -> Self {
        Self {
            suppressed_keys: HashSet::new(),
            recent_serials: VecDeque::with_capacity(RECENT_INPUT_SERIAL_LIMIT),
            pointer_location: (0.0, 0.0).into(),
            cursor_image: CursorImageStatus::default_named(),
        }
    }
}

impl InputState {
    pub(crate) fn record_serial(&mut self, serial: Serial, focus: ObjectId) {
        if self.recent_serials.len() == RECENT_INPUT_SERIAL_LIMIT {
            self.recent_serials.pop_front();
        }
        self.recent_serials.push_back((serial, focus));
    }

    pub(crate) fn recognizes_serial(&self, serial: Serial, root: &ObjectId) -> bool {
        self.recent_serials
            .iter()
            .any(|(known, focus)| *known == serial && focus.same_client_as(root))
    }

    fn filter_shortcut(
        &mut self,
        keycode: Keycode,
        key_state: KeyState,
        modifiers: &ModifiersState,
        keysym: KeysymHandle<'_>,
    ) -> FilterResult<Option<Action>> {
        if key_state == KeyState::Released && self.suppressed_keys.remove(&keycode) {
            return FilterResult::Intercept(None);
        }
        if key_state != KeyState::Pressed || modifiers.ctrl || modifiers.alt {
            return FilterResult::Forward;
        }

        let raw_keysym = keysym.raw_latin_sym_or_raw_current_sym();
        let action = if modifiers.logo && !modifiers.shift && raw_keysym == Some(Keysym::Return) {
            Some(Action::LaunchTerminal)
        } else if modifiers.logo && modifiers.shift && raw_keysym == Some(Keysym::q) {
            Some(Action::Quit)
        } else {
            None
        };

        match action {
            Some(action) => {
                self.suppressed_keys.insert(keycode);
                FilterResult::Intercept(Some(action))
            }
            None => FilterResult::Forward,
        }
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
        info!(?action, "bootstrap shortcut matched");
    }
    action
}
