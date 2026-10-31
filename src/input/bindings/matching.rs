use smithay::{backend::input::Keycode, input::keyboard::KeysymHandle};
use sweets_config::{BindingKey, BindingKeyCode, BindingLayout, BindingModifiers, BindingTrigger};

use super::{ModeTrie, ShortcutNode};

pub(super) fn current_keysym(handle: &KeysymHandle<'_>) -> Option<u32> {
    // Smithay resolves per-key group wrapping before reading level zero!
    handle.raw_syms().first().map(|sym| sym.raw())
}

/// physical keys win, then active-layout symbols, then Latin fallback
pub(super) fn exact_key_child(
    nodes: &[ShortcutNode],
    starting_node: usize,
    modifiers: Option<BindingModifiers>,
    keycode: Keycode,
    keysym: Option<u32>,
    current_keysym: Option<u32>,
) -> Option<usize> {
    let modifiers = modifiers?;
    let children = &nodes.get(starting_node)?.children;
    children
        .get(&BindingTrigger::KeyCode(BindingKeyCode::new(
            modifiers,
            keycode.raw(),
        )))
        .copied()
        .or_else(|| {
            [
                (BindingLayout::Current, current_keysym),
                (BindingLayout::LatinFallback, keysym),
            ]
            .into_iter()
            .find_map(|(layout, sym)| {
                children
                    .get(&BindingTrigger::Key(BindingKey::with_layout(
                        modifiers, sym?, layout,
                    )))
                    .copied()
            })
        })
}

/// exact modifier chords win before any permissive chord
pub(super) fn key_child(
    trie: &ModeTrie,
    starting_node: usize,
    modifiers: Option<BindingModifiers>,
    keycode: Keycode,
    keysym: Option<u32>,
    current_keysym: Option<u32>,
) -> Option<usize> {
    let active = modifiers?;
    exact_key_child(
        &trie.nodes,
        starting_node,
        modifiers,
        keycode,
        keysym,
        current_keysym,
    )
    .or_else(|| {
        if starting_node != 0 {
            return None;
        }
        let matches = |(required, _): &(BindingModifiers, usize)| active.contains(*required);
        trie.extra_keycodes
            .get(&keycode.raw())
            .filter(|candidate| matches(candidate))
            .or_else(|| {
                [
                    (BindingLayout::Current, current_keysym),
                    (BindingLayout::LatinFallback, keysym),
                ]
                .into_iter()
                .find_map(|(layout, sym)| {
                    trie.extra_keysyms
                        .get(&(layout, sym?))
                        .filter(|candidate| matches(candidate))
                })
            })
            .map(|(_, node)| *node)
    })
}
