use std::{
    path::Path,
    time::{Duration, Instant},
};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, keysyms as key},
};
use sweets_config::BindingModifiers;

use super::super::{Action, ShortcutEvent, ShortcutState};

const MUTE: Keycode = Keycode::new(121);
const NONE: Option<BindingModifiers> = Some(BindingModifiers::new(false, false, false, false));
const SUPER: Option<BindingModifiers> = Some(BindingModifiers::new(false, false, false, true));

fn key(
    shortcuts: &mut ShortcutState,
    keycode: Keycode,
    state: KeyState,
    keysym: u32,
    now: Instant,
) -> FilterResult<Option<Action>> {
    key_with_modifiers(shortcuts, keycode, state, keysym, NONE, now)
}

fn key_with_modifiers(
    shortcuts: &mut ShortcutState,
    keycode: Keycode,
    state: KeyState,
    keysym: u32,
    modifiers: Option<BindingModifiers>,
    now: Instant,
) -> FilterResult<Option<Action>> {
    let event = ShortcutEvent {
        keycode,
        state,
        modifiers,
        keysym: Some(keysym),
        current_keysym: Some(keysym),
        virtual_terminal: None,
        locked: false,
    };
    match shortcuts.filter_key(event, false, now) {
        FilterResult::Forward => FilterResult::Forward,
        FilterResult::Intercept(action) => {
            FilterResult::Intercept(action.map(|action| action.action))
        }
    }
}

#[test]
fn hold_deadline_selects_one_action_and_balances_its_release() {
    use crate::input::HoldTimerUpdate;
    let config = sweets_config::load_source(
        Path::new("/test/hold.lua"),
        br#"
        sweets.bind("F10", "close", { hold = { after = 500, action = "toggle_floating" } })
    "#,
    )
    .expect("hold binding");
    let code = Keycode::new(76);
    for elapsed in [499, 500, 501] {
        let mut shortcuts = ShortcutState::new(&config);
        let start = Instant::now();
        assert!(matches!(
            key(&mut shortcuts, code, KeyState::Pressed, key::KEY_F10, start),
            FilterResult::Intercept(None)
        ));
        let revision = match shortcuts.hold.take_update() {
            HoldTimerUpdate::Schedule { revision, deadline } => {
                assert_eq!(deadline, start + Duration::from_millis(500));
                revision
            }
            _ => panic!("hold deadline missing"),
        };
        assert!(
            shortcuts
                .hold_tick(revision, start + Duration::from_millis(499))
                .is_none()
        );
        let released = key(
            &mut shortcuts,
            code,
            KeyState::Released,
            key::KEY_F10,
            start + Duration::from_millis(elapsed),
        );
        assert!(
            matches!(released, FilterResult::Intercept(Some(action)) if action == if elapsed < 500 { Action::Close } else { Action::ToggleFloating })
        );
        assert!(
            shortcuts
                .hold_tick(revision, start + Duration::from_secs(1))
                .is_none()
        );
        assert!(shortcuts.suppressed_keys.is_empty());
    }
    let mut shortcuts = ShortcutState::new(&config);
    let start = Instant::now();
    key(&mut shortcuts, code, KeyState::Pressed, key::KEY_F10, start);
    let HoldTimerUpdate::Schedule { revision, .. } = shortcuts.hold.take_update() else {
        panic!("deadline")
    };
    assert!(matches!(
        key(
            &mut shortcuts,
            code,
            KeyState::Pressed,
            key::KEY_F10,
            start + Duration::from_millis(100)
        ),
        FilterResult::Intercept(None)
    ));
    assert!(
        matches!(shortcuts.hold_tick(revision, start + Duration::from_millis(500)), Some(action) if action.action == Action::ToggleFloating)
    );
    assert!(
        shortcuts
            .hold_tick(revision, start + Duration::from_secs(1))
            .is_none()
    );
    assert!(matches!(
        key(
            &mut shortcuts,
            code,
            KeyState::Released,
            key::KEY_F10,
            start + Duration::from_secs(1)
        ),
        FilterResult::Intercept(None)
    ));
}

#[test]
fn cancelled_holds_cannot_fire_or_leak_a_release_after_replacement() {
    use crate::input::HoldTimerUpdate;
    let config = sweets_config::load_source(
        Path::new("/test/hold.lua"),
        br#"
        sweets.bind("F10", "close", { hold = { after = 500, action = "toggle_floating" } })
    "#,
    )
    .expect("hold binding");
    let code = Keycode::new(76);
    for cause in 0..5 {
        let mut shortcuts = ShortcutState::new(&config);
        let start = Instant::now();
        key(&mut shortcuts, code, KeyState::Pressed, key::KEY_F10, start);
        let HoldTimerUpdate::Schedule { revision, .. } = shortcuts.hold.take_update() else {
            panic!("deadline")
        };
        match cause {
            0 => {
                key(
                    &mut shortcuts,
                    MUTE,
                    KeyState::Pressed,
                    key::KEY_XF86AudioMute,
                    start,
                );
            }
            1 => {
                key_with_modifiers(
                    &mut shortcuts,
                    Keycode::new(50),
                    KeyState::Released,
                    key::KEY_Shift_L,
                    SUPER,
                    start,
                );
            }
            2 => shortcuts.replace_bindings(&config),
            3 => {
                shortcuts
                    .hold
                    .key(code, KeyState::Released, NONE, true, false, start);
            }
            _ => shortcuts.hold.cancel(),
        }
        assert!(
            shortcuts
                .hold_tick(revision, start + Duration::from_secs(1))
                .is_none()
        );
        assert!(matches!(
            key(
                &mut shortcuts,
                code,
                KeyState::Released,
                key::KEY_F10,
                start + Duration::from_secs(1)
            ),
            FilterResult::Intercept(None)
        ));
        key(
            &mut shortcuts,
            code,
            KeyState::Pressed,
            key::KEY_F10,
            start + Duration::from_secs(2),
        );
        assert!(
            shortcuts
                .hold_tick(revision, start + Duration::from_secs(3))
                .is_none()
        );
        assert!(matches!(
            key(
                &mut shortcuts,
                code,
                KeyState::Released,
                key::KEY_F10,
                start + Duration::from_millis(2100)
            ),
            FilterResult::Intercept(Some(Action::Close))
        ));
    }
}
