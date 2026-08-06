use crate::input::InputOrigin;

use super::State;

impl State {
    pub(super) fn reveal_cursor_after_pointer_activity(&mut self, origin: InputOrigin) {
        let changed = self.input.reveal_cursor_after_pointer_activity(origin);
        self.finish_cursor_visibility_change(changed);
    }

    pub(super) fn apply_follow_cursor_visibility(&mut self) {
        let changed = self.input.apply_follow_cursor_visibility();
        self.finish_cursor_visibility_change(changed);
    }

    pub(in crate::protocol) fn finish_cursor_visibility_change(&mut self, changed: bool) {
        if !changed {
            return;
        }
        self.cursor_theme.cursor_changed();
        self.sync_cursor_surface_state();
        self.redraw_requested = true;
    }
}
