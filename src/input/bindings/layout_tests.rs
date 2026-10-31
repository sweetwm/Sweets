use std::{path::Path, time::Instant};

use smithay::{
    backend::input::{KeyState, Keycode},
    input::keyboard::{FilterResult, keysyms as key},
};
use sweets_config::BindingModifiers;
use xkbcommon::xkb;

use super::{Action, ShortcutEvent, ShortcutState};

fn config(source: &str) -> sweets_config::Config {
    sweets_config::load_source(Path::new("/test/layout.lua"), source.as_bytes())
        .expect("valid bindings")
}

fn event(state: KeyState, current: u32) -> ShortcutEvent {
    ShortcutEvent {
        keycode: Keycode::new(38),
        state,
        modifiers: Some(BindingModifiers::new(false, false, false, false)),
        keysym: Some(key::KEY_a),
        current_keysym: Some(current),
        virtual_terminal: None,
        locked: false,
    }
}

fn action(shortcuts: &mut ShortcutState, event: ShortcutEvent) -> Option<Action> {
    match shortcuts.filter_event(event, false, Instant::now()) {
        FilterResult::Intercept(Some(dispatch)) => Some(dispatch.action),
        _ => None,
    }
}

#[test]
fn compiled_groups_match_current_symbols_before_latin_fallback() {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let map = xkb::Keymap::new_from_names(
        &context,
        "",
        "",
        "us,de,ru",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .expect("compiled keymap");
    let mut state = xkb::State::new(&map);
    let config = config(
        r#"
        sweets.bind("y", "close")
        sweets.bind("z", "close")
        sweets.bind("z", "reload", {layout_dependent=true})
        sweets.bind("Cyrillic_en", "show_bindings", {layout_dependent=true})
    "#,
    );
    for (group, expected) in [
        (0, Action::Close),
        (1, Action::ReloadConfig),
        (2, Action::ShowBindings),
    ] {
        state.update_mask(0, 0, 0, 0, 0, group);
        let code = Keycode::new(29);
        let current = map.key_get_syms_by_level(code, state.key_get_layout(code), 0)[0].raw();
        let mut shortcuts = ShortcutState::new(&config);
        let mut input = event(KeyState::Pressed, current);
        input.keycode = code;
        input.keysym = Some(if group == 1 { key::KEY_z } else { key::KEY_y });
        assert_eq!(action(&mut shortcuts, input), Some(expected));
    }
}

#[test]
fn physical_and_exact_modifier_tiers_keep_their_precedence() {
    let source = r#"
        sweets.bind("a", "close")
        sweets.bind("Cyrillic_ef", "reload", {layout_dependent=true,allow_extra_modifiers=true})
        sweets.bind("code:38", "show_bindings", {allow_extra_modifiers=true})
        sweets.bind("Shift+a", "hide_cursor")
    "#;
    let parsed = config(source);
    let mut shortcuts = ShortcutState::new(&parsed);
    assert_eq!(
        action(
            &mut shortcuts,
            event(KeyState::Pressed, key::KEY_Cyrillic_ef)
        ),
        Some(Action::ShowBindings)
    );
    let mut shortcuts = ShortcutState::new(&parsed);
    let mut input = event(KeyState::Pressed, key::KEY_Cyrillic_ef);
    input.modifiers = Some(BindingModifiers::new(false, true, false, false));
    assert_eq!(action(&mut shortcuts, input), Some(Action::HideCursor));
}

#[test]
fn held_release_cannot_change_symbol_owner_or_arm_a_new_action() {
    let source = r#"
        sweets.bind("a", "close", {on="release"})
        sweets.bind("Cyrillic_ef", "reload", {layout_dependent=true,on="release"})
    "#;
    let parsed = config(source);
    let mut shortcuts = ShortcutState::new(&parsed);
    assert!(
        action(
            &mut shortcuts,
            event(KeyState::Pressed, key::KEY_Cyrillic_ef)
        )
        .is_none()
    );
    assert!(action(&mut shortcuts, event(KeyState::Released, key::KEY_a)).is_none());
    assert_eq!(
        shortcuts
            .take_release_action()
            .map(|dispatch| dispatch.action),
        Some(Action::ReloadConfig)
    );
    let config =
        config(r#"sweets.bind("Cyrillic_ef", "reload", {layout_dependent=true,on="release"})"#);
    let mut shortcuts = ShortcutState::new(&config);
    action(&mut shortcuts, event(KeyState::Pressed, key::KEY_a));
    action(
        &mut shortcuts,
        event(KeyState::Released, key::KEY_Cyrillic_ef),
    );
    assert!(shortcuts.take_release_action().is_none());
}

#[test]
fn layout_policy_is_part_of_override_unbind_and_sequence_identity() {
    let config = config(
        r#"
        sweets.bind("a", "close")
        sweets.bind("a", "reload", {layout_dependent=true,all_modes=true})
        sweets.bind("F6 Cyrillic_ef", "show_bindings", {layout_dependent=true})
        sweets.mode("test", function()
            sweets.bind("Escape", "mode", "default")
            sweets.unbind("a", {layout_dependent=true})
        end)
    "#,
    );
    assert_eq!(
        config
            .bindings()
            .iter()
            .filter(|binding| binding.trigger_text() == "a")
            .count(),
        2
    );
    let mut shortcuts = ShortcutState::new(&config);
    let mut prefix = event(KeyState::Pressed, key::KEY_F6);
    prefix.keysym = Some(key::KEY_F6);
    prefix.keycode = Keycode::new(72);
    action(&mut shortcuts, prefix);
    assert_eq!(
        action(
            &mut shortcuts,
            event(KeyState::Pressed, key::KEY_Cyrillic_ef)
        ),
        Some(Action::ShowBindings)
    );
    assert!(
        !config.binding_modes()[0]
            .bindings()
            .iter()
            .any(|b| b.layout_dependent())
    );
}

#[test]
fn invalid_layout_declarations_reject_the_candidate() {
    for source in [
        r#"sweets.bind("a", "close", {layout_dependent="true"})"#,
        r#"sweets.bind("code:38", "close", {layout_dependent=true})"#,
        r#"sweets.bind("F6 code:38", "close", {layout_dependent=true})"#,
        r#"sweets.bind_mouse("BTN_LEFT", "close", {layout_dependent=true})"#,
        r#"sweets.bind_scroll("up", "close", {layout_dependent=true})"#,
        r#"sweets.bind("a", "close", {layout_dependent=true}); sweets.bind("a", "reload", {layout_dependent=true})"#,
        r#"sweets.bind("a", "close", {layout_dependent=true}); sweets.bind("a b", "reload", {layout_dependent=true})"#,
        r#"sweets.bind("a", "close", {layout_dependent=true,allow_extra_modifiers=true}); sweets.bind("Shift+a", "reload", {layout_dependent=true,allow_extra_modifiers=true})"#,
    ] {
        assert!(
            sweets_config::load_source(Path::new("/test/layout.lua"), source.as_bytes()).is_err(),
            "accepted {source}"
        );
    }
}
