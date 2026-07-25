use smithay::{
    backend::input::{Event, InputBackend, InputEvent, KeyboardKeyEvent},
    input::keyboard::FilterResult,
    utils::SERIAL_COUNTER,
};
use tracing::trace;

use crate::protocol::State;

pub(crate) fn handle_event<I: InputBackend>(state: &mut State, event: InputEvent<I>) {
    if let InputEvent::Keyboard { event } = event {
        handle_keyboard_event::<I>(state, event);
    }
}

fn handle_keyboard_event<I: InputBackend>(state: &mut State, event: I::KeyboardKeyEvent) {
    let keycode = event.key_code();
    let key_state = event.state();
    let time = event.time_msec();
    let keyboard = state.keyboard();

    trace!(
        ?keycode,
        ?key_state,
        pressed_keys = event.count(),
        "keyboard key"
    );

    let _intercepted = keyboard.input(
        state,
        keycode,
        key_state,
        SERIAL_COUNTER.next_serial(),
        time,
        |_state, _modifiers, _keysym| FilterResult::<()>::Forward,
    );
}
