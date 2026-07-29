use xkbcommon::xkb::keysyms as key;

use crate::binding::{
    BindingAction, BindingKey, BindingModifiers, CTRL, CycleDirection, DirectCommand, Direction,
    KeyBinding, ModKey, ResizeDirection, SHIFT,
};

pub(crate) fn default_bindings(mod_key: ModKey) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    let base = mod_key.bit();
    push(
        &mut bindings,
        base,
        key::KEY_Return,
        BindingAction::Spawn(DirectCommand::new(vec!["foot".to_owned()])),
    );
    push(&mut bindings, base, key::KEY_q, BindingAction::Close);
    push(&mut bindings, base | SHIFT, key::KEY_q, BindingAction::Quit);
    push(
        &mut bindings,
        base | SHIFT,
        key::KEY_r,
        BindingAction::ReloadConfig,
    );
    push(
        &mut bindings,
        base,
        key::KEY_Escape,
        BindingAction::ToggleShortcutsInhibit,
    );
    push(
        &mut bindings,
        base,
        key::KEY_space,
        BindingAction::ToggleFloating,
    );
    push(
        &mut bindings,
        base,
        key::KEY_f,
        BindingAction::ToggleFullscreen,
    );

    for number in 1..=10 {
        let keysym = if number == 10 {
            key::KEY_0
        } else {
            key::KEY_1 + u32::from(number - 1)
        };
        push(
            &mut bindings,
            base,
            keysym,
            BindingAction::SwitchWorkspace(number),
        );
        push(
            &mut bindings,
            base | SHIFT,
            keysym,
            BindingAction::MoveToWorkspace(number),
        );
    }

    add_focus_defaults(&mut bindings, base);
    add_move_defaults(&mut bindings, base);
    add_output_defaults(&mut bindings, base);
    add_resize_defaults(&mut bindings, base);
    bindings
}

fn add_focus_defaults(bindings: &mut Vec<KeyBinding>, base: u8) {
    push(
        bindings,
        base,
        key::KEY_j,
        BindingAction::FocusCycle(CycleDirection::Next),
    );
    push(
        bindings,
        base,
        key::KEY_k,
        BindingAction::FocusCycle(CycleDirection::Previous),
    );
    for (keysym, direction) in [
        (key::KEY_h, Direction::Left),
        (key::KEY_l, Direction::Right),
        (key::KEY_Left, Direction::Left),
        (key::KEY_Right, Direction::Right),
        (key::KEY_Up, Direction::Up),
        (key::KEY_Down, Direction::Down),
    ] {
        push(
            bindings,
            base,
            keysym,
            BindingAction::FocusDirection(direction),
        );
    }
}

fn add_move_defaults(bindings: &mut Vec<KeyBinding>, base: u8) {
    for (keysym, direction) in direction_keys() {
        push(
            bindings,
            base | SHIFT,
            keysym,
            BindingAction::MoveDirection(direction),
        );
    }
}

fn add_output_defaults(bindings: &mut Vec<KeyBinding>, base: u8) {
    for (keysym, direction) in direction_keys() {
        push(
            bindings,
            base | CTRL,
            keysym,
            BindingAction::FocusOutput(direction),
        );
        push(
            bindings,
            base | CTRL | SHIFT,
            keysym,
            BindingAction::MoveToOutput(direction),
        );
    }
}

fn add_resize_defaults(bindings: &mut Vec<KeyBinding>, base: u8) {
    for keysym in [key::KEY_equal, key::KEY_KP_Add] {
        push(
            bindings,
            base,
            keysym,
            BindingAction::ResizeMaster(ResizeDirection::Grow),
        );
    }
    for keysym in [key::KEY_minus, key::KEY_KP_Subtract] {
        push(
            bindings,
            base,
            keysym,
            BindingAction::ResizeMaster(ResizeDirection::Shrink),
        );
    }
}

fn direction_keys() -> [(u32, Direction); 8] {
    [
        (key::KEY_h, Direction::Left),
        (key::KEY_l, Direction::Right),
        (key::KEY_k, Direction::Up),
        (key::KEY_j, Direction::Down),
        (key::KEY_Left, Direction::Left),
        (key::KEY_Right, Direction::Right),
        (key::KEY_Up, Direction::Up),
        (key::KEY_Down, Direction::Down),
    ]
}

fn push(bindings: &mut Vec<KeyBinding>, modifiers: u8, keysym: u32, action: BindingAction) {
    bindings.push(KeyBinding::new(
        BindingKey::new(BindingModifiers::from_bits(modifiers), keysym),
        action,
    ));
}
