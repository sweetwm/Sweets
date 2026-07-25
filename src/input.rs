use std::collections::HashSet;

use smithay::{
    backend::input::{Event, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, Keycode},
    input::keyboard::{FilterResult, Keysym, KeysymHandle, ModifiersState},
    utils::SERIAL_COUNTER,
};
use tracing::{info, trace};

use crate::protocol::State;

#[derive(Debug)]
pub(crate) enum Action {
    LaunchTerminal,
    Quit,
}

#[derive(Default)]
pub(crate) struct InputState {
    suppressed_keys: HashSet<Keycode>,
}

impl InputState {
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
    if let InputEvent::Keyboard { event } = event {
        return handle_keyboard_event::<I>(state, event);
    }
    None
}

fn handle_keyboard_event<I: InputBackend>(
    state: &mut State,
    event: I::KeyboardKeyEvent,
) -> Option<Action> {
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

    let action = keyboard
        .input(
            state,
            keycode,
            key_state,
            SERIAL_COUNTER.next_serial(),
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
