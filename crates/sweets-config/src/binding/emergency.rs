use xkbcommon::xkb::keysyms as key;

use crate::binding::{
    Binding, BindingAction, BindingButton, BindingKey, BindingModifiers, BindingTrigger,
    CycleDirection, DirectCommand, Direction, ModKey, ResizeAxis, ResizeDirection, SHIFT,
};

/// evdev codes of the two buttons the built-in interactive grabs use
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// bindings present before any configuration is applied
pub(crate) fn emergency_bindings(mod_key: ModKey) -> Vec<Binding> {
    let mut bindings = Vec::new();
    let base = mod_key.bit();
    push(
        &mut bindings,
        base,
        key::KEY_Return,
        BindingAction::Spawn(DirectCommand::new(vec!["foot".to_owned()])),
    );
    push(&mut bindings, base, key::KEY_q, BindingAction::Close);
    push(
        &mut bindings,
        base | SHIFT,
        key::KEY_q,
        BindingAction::Quit { confirm: true },
    );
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
        base | SHIFT,
        key::KEY_slash,
        BindingAction::ShowBindings,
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
    push_button(&mut bindings, base, BTN_LEFT, BindingAction::MoveWindow);
    push_button(
        &mut bindings,
        base,
        BTN_RIGHT,
        BindingAction::ResizeWindow {
            keep_aspect: false,
            corner: super::ResizeCorner::Automatic,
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

fn push(bindings: &mut Vec<Binding>, modifiers: u8, keysym: u32, action: BindingAction) {
    bindings.push(Binding::new(
        BindingTrigger::Key(BindingKey::new(
            BindingModifiers::from_bits(modifiers),
            keysym,
        )),
        action,
    ));
}

fn push_button(bindings: &mut Vec<Binding>, modifiers: u8, button: u32, action: BindingAction) {
    bindings.push(Binding::new(
        BindingTrigger::Button(BindingButton::new(
            BindingModifiers::from_bits(modifiers),
            button,
        )),
        action,
    ));
}
