use std::time::{Duration, Instant};

use crate::input::{CursorInactivityDeadline, CursorInactivityTimerUpdate, InputOrigin};

use super::State;

impl State {
    pub(crate) fn hide_cursor(&mut self) {
        let changed = self.input.hide_cursor();
        self.finish_cursor_visibility_change(changed);
    }

    pub(crate) fn show_cursor(&mut self) {
        let changed = self.input.show_cursor();
        self.finish_cursor_visibility_change(changed);
    }

    pub(super) fn reveal_cursor_after_pointer_activity(&mut self, origin: InputOrigin) {
        let changed = self.input.reveal_cursor_after_pointer_activity(origin);
        self.finish_cursor_visibility_change(changed);
    }

    /// hide the cursor after a physical key press when the policy asks for it
    ///
    /// reached from the physical input dispatcher only. Virtual keyboards and
    /// input methods must not hide it!
    pub(crate) fn hide_cursor_after_key_press(&mut self) {
        let changed = self.input.hide_cursor_after_key_press();
        self.finish_cursor_visibility_change(changed);
    }

    pub(crate) fn take_cursor_inactivity_timer_update(&mut self) -> CursorInactivityTimerUpdate {
        self.input.take_cursor_inactivity_timer_update()
    }

    pub(crate) fn handle_cursor_inactivity_timeout(&mut self, revision: u64) -> Option<Duration> {
        match self
            .input
            .handle_cursor_inactivity_timeout(revision, Instant::now())
        {
            CursorInactivityDeadline::Pending(remaining) => Some(remaining),
            CursorInactivityDeadline::Stale => None,
            CursorInactivityDeadline::Expired => {
                let changed = self.input.hide_cursor_after_inactivity();
                self.finish_cursor_visibility_change(changed);
                None
            }
        }
    }

    pub(super) fn apply_follow_cursor_visibility(&mut self) {
        let changed = self.input.apply_follow_cursor_visibility();
        self.finish_cursor_visibility_change(changed);
    }

    pub(in crate::protocol) fn finish_cursor_visibility_change(&mut self, changed: bool) {
        if !changed {
            return;
        }
        tracing::debug!(
            state = self.input.cursor_visibility_log_name(),
            "cursor visibility changed"
        );
        self.cursor_theme.cursor_changed();
        self.sync_cursor_surface_state();
        self.redraw_requested = true;
    }
}
