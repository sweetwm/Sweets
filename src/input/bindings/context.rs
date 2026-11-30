use sweets_config::{BindingContext, BindingTrigger};

use super::{ModeTrie, ShortcutState};

impl ModeTrie {
    pub(super) fn pointer_child(
        &self,
        trigger: BindingTrigger,
        context: BindingContext,
    ) -> Option<usize> {
        if let Some(child) = self.nodes.get(self.desktop_root)?.children.get(&trigger) {
            if context == BindingContext::Desktop {
                return Some(*child);
            }
            tracing::debug!(?trigger, "declined a desktop binding outside desktop space");
        }
        self.nodes.first()?.children.get(&trigger).copied()
    }
}

impl ShortcutState {
    pub(in crate::input) fn uses_desktop_pointer_context(&self) -> bool {
        self.modes.get(self.current).is_some_and(|trie| {
            trie.nodes
                .get(trie.desktop_root)
                .is_some_and(|root| !root.children.is_empty())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Action, ButtonMatch, ShortcutState};
    use std::{path::Path, time::Instant};
    use sweets_config::{BindingContext, BindingModifiers, ScrollDirection};

    #[test]
    fn desktop_precedence_keeps_its_cooldown_and_release_after_reload() {
        let config = sweets_config::load_source(
            Path::new("/test/context.lua"),
            br#"
            sweets.bind_mouse("BTN_RIGHT", "close")
            sweets.bind_mouse("BTN_RIGHT", "toggle_floating", {context="desktop", cooldown=300})
            sweets.bind_scroll("ScrollDown", "close", {context="desktop"})
        "#,
        )
        .expect("valid pointer contexts");
        let mut shortcuts = ShortcutState::new(&config);
        let modifiers = Some(BindingModifiers::new(false, false, false, false));
        let now = Instant::now();
        assert!(
            matches!(shortcuts.match_button(0x111, modifiers, false, BindingContext::Desktop, false, now),
            Some(ButtonMatch::Action(action)) if action.action == Action::ToggleFloating)
        );
        assert!(shortcuts.release_suppressed_button(0x111));
        assert_eq!(
            shortcuts.match_button(0x111, modifiers, false, BindingContext::Desktop, false, now),
            Some(ButtonMatch::CoolingDown)
        );
        shortcuts.replace_bindings(&sweets_config::Config::default());
        assert!(shortcuts.release_suppressed_button(0x111));
        shortcuts.replace_bindings(&config);
        assert!(
            matches!(shortcuts.match_button(0x111, modifiers, false, BindingContext::All, false, now),
            Some(ButtonMatch::Action(action)) if action.action == Action::Close)
        );
        assert!(!shortcuts.scroll_is_bound(modifiers, false, BindingContext::All));
        assert!(shortcuts.scroll_is_bound(modifiers, false, BindingContext::Desktop));
        assert!(
            shortcuts
                .match_scroll(
                    ScrollDirection::Down,
                    modifiers,
                    false,
                    BindingContext::All,
                    now
                )
                .is_none()
        );
        assert!(
            shortcuts
                .match_scroll(
                    ScrollDirection::Down,
                    modifiers,
                    false,
                    BindingContext::Desktop,
                    now
                )
                .is_some()
        );
        assert!(
            shortcuts
                .match_scroll(
                    ScrollDirection::Down,
                    modifiers,
                    true,
                    BindingContext::All,
                    now
                )
                .is_none()
        );
    }
}
