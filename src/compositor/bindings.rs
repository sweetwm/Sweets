use crate::{notify::BindingsContent, protocol::State};

impl State {
    /// the index of the set the trie matches right now. Mode names are unique,
    /// so the active name finds its set in the active configuration
    pub(crate) fn active_binding_mode_index(&self) -> sweets_config::BindingModeIndex {
        self.binding_mode()
            .and_then(|name| self.active_config.current().binding_mode_index(name))
            .unwrap_or_default()
    }

    /// the active set as the bindings overlay lists it
    pub(crate) fn bindings_overlay_content(&self) -> BindingsContent {
        let config = self.active_config.current();
        let index = self.active_binding_mode_index();
        BindingsContent::new(
            self.binding_mode(),
            config.binding_set(index),
            config.binding_modes(),
        )
    }
}
