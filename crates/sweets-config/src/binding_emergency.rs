use xkbcommon::xkb::keysyms as key;

use crate::binding::{
    BindingAction, BindingKey, BindingModifiers, CycleDirection, DirectCommand, Direction,
    KeyBinding, ModKey, ResizeAxis, ResizeDirection, SHIFT,
};

pub(crate) fn emergency_bindings(mod_key: ModKey) -> Vec<KeyBinding> {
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
        base | SHIFT,
        key::KEY_e,
        BindingAction::DismissError,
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
    push(
        &mut bindings,
        base,
        key::KEY_j,
        BindingAction::FocusCycle(CycleDirection::Next),
    );
    push(
        &mut bindings,
        base,
        key::KEY_k,
        BindingAction::FocusCycle(CycleDirection::Previous),
    );
    for (keysym, direction) in direction_keys() {
        push(
            &mut bindings,
            base | SHIFT,
            keysym,
            BindingAction::MoveDirection(direction),
        );
    }
    push(
        &mut bindings,
        base,
        key::KEY_equal,
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Grow,
        },
    );
    push(
        &mut bindings,
        base,
        key::KEY_minus,
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Horizontal,
            direction: ResizeDirection::Shrink,
        },
    );
    push(
        &mut bindings,
        base | SHIFT,
        key::KEY_equal,
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Grow,
        },
    );
    push(
        &mut bindings,
        base | SHIFT,
        key::KEY_minus,
        BindingAction::ResizeFocused {
            axis: ResizeAxis::Vertical,
            direction: ResizeDirection::Shrink,
        },
    );
    bindings
}

fn direction_keys() -> [(u32, Direction); 4] {
    [
        (key::KEY_h, Direction::Left),
        (key::KEY_l, Direction::Right),
        (key::KEY_k, Direction::Up),
        (key::KEY_j, Direction::Down),
    ]
}

fn push(bindings: &mut Vec<KeyBinding>, modifiers: u8, keysym: u32, action: BindingAction) {
    bindings.push(KeyBinding::new(
        BindingKey::new(BindingModifiers::from_bits(modifiers), keysym),
        action,
    ));
}
