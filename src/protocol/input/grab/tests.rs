use smithay::{
    backend::input::{ButtonState, InputTime},
    input::pointer::ButtonEvent,
    reexports::wayland_server::Display,
    utils::SERIAL_COUNTER,
};

use crate::{input::PointerButtonSource, protocol::State};

#[test]
fn consumed_secondary_releases_do_not_leave_an_implicit_grab_stuck() {
    let display = Display::<State>::new().expect("test Wayland display");
    let config = sweets_config::Config::default();
    let (_cursor_worker, cursor_loader, _cursor_results) =
        crate::cursor::CursorWorker::start().expect("test cursor worker");
    let cursor_theme = crate::cursor::CursorThemeState::new(config.cursor(), cursor_loader);
    let mut state =
        State::new(&display.handle(), &config, cursor_theme, None, false).expect("test state");
    let pointer = state.pointer();
    let source = PointerButtonSource::Physical("test".into());
    for secondary_first in [true, false] {
        for button in [super::BTN_LEFT, super::BTN_RIGHT] {
            state
                .input
                .record_pointer_button(button, ButtonState::Pressed, &source);
            pointer.button(
                &mut state,
                &ButtonEvent {
                    button,
                    state: ButtonState::Pressed,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: InputTime::from_millis(1),
                },
            );
        }
        state.input.suppress_button(super::BTN_RIGHT);
        let releases = if secondary_first {
            [super::BTN_RIGHT, super::BTN_LEFT]
        } else {
            [super::BTN_LEFT, super::BTN_RIGHT]
        };
        for button in releases {
            state.pointer_button(
                button,
                ButtonState::Released,
                InputTime::from_millis(2),
                &source,
            );
        }
        assert!(!pointer.is_grabbed(), "release order: {releases:?}");
        for state_value in [ButtonState::Pressed, ButtonState::Released] {
            state.pointer_button(
                super::BTN_LEFT,
                state_value,
                InputTime::from_millis(3),
                &source,
            );
        }
        assert!(
            !pointer.is_grabbed(),
            "the next click must release its grab"
        );
    }
}
