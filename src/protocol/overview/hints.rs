use smithay::input::keyboard::{KeysymHandle, ModifiersState, keysyms};

use crate::{
    notify::hints::{HintsRequest, HintsResult},
    protocol::State,
};

impl State {
    fn overview_hints_allowed(&self) -> bool {
        self.overview_open()
            && self.overview_withholds_keyboard()
            && !self.keyboard.is_grabbed()
            && !self.pointer().is_grabbed()
    }

    pub(crate) fn overview_hint_key(
        &self,
        modified: u32,
        keysym: &KeysymHandle<'_>,
        modifiers: &ModifiersState,
    ) -> Option<u32> {
        if !self.shell.overview_hints_active() || !self.overview_hints_allowed() {
            return None;
        }
        if matches!(modified, keysyms::KEY_Escape | keysyms::KEY_BackSpace) {
            return Some(modified);
        }
        if modifiers.ctrl || modifiers.alt || modifiers.logo {
            return None;
        }
        keysym
            .raw_latin_sym_or_raw_current_sym()
            .map(|key| key.raw())
            .filter(|key| (u32::from(b'a')..=u32::from(b'z')).contains(key))
    }

    pub(crate) fn toggle_overview_hints(&mut self) {
        if !self.overview_hints_allowed() {
            tracing::debug!("Overview window hints refused while input belongs elsewhere");
            return;
        }
        self.redraw_requested |= self.shell.toggle_overview_hints();
    }

    pub(crate) fn type_overview_hint(&mut self, key: u32) {
        if !self.overview_hints_allowed() {
            self.refresh_overview_hints();
            return;
        }
        if let Some(view) = self.shell.type_overview_hint(key) {
            self.focus_view(view, crate::shell::CoverPolicy::Exit);
            if self.overview_open() {
                self.toggle_overview(None);
            }
        }
        self.request_redraw();
    }

    pub(crate) fn refresh_overview_hints(&mut self) {
        if !self.overview_hints_allowed() {
            self.redraw_requested |= self.shell.cancel_overview_hints();
        }
    }

    pub(crate) fn take_overview_hints_request(&mut self) -> Option<HintsRequest> {
        self.shell.take_overview_hints_request()
    }

    pub(crate) fn retry_overview_hints(&mut self) {
        self.shell.retry_overview_hints();
    }

    pub(crate) fn apply_overview_hints(&mut self, result: HintsResult) {
        self.redraw_requested |= self.shell.apply_overview_hints(result);
    }
}
