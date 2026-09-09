use std::time::{Duration, Instant};

use tracing::debug;

use super::State;
use crate::{
    desktop::{CycleDirection, ViewId},
    notify::{SwitcherContent, SwitcherRequest, SwitcherResult, output_spec},
    switcher::{SwitcherCancel, SwitcherStep},
};

impl State {
    /// One `recent_next` or `recent_previous`. Opening freezes the recency
    /// order, so committing a focus part way through cannot reorder the list
    /// under the user's hand
    pub(crate) fn advance_recent_windows(&mut self, direction: CycleDirection) {
        if !self.switcher.config().enabled() {
            return;
        }
        if self.is_session_locked() {
            return;
        }
        if !self.switcher.is_open() && !self.recent_windows_may_open() {
            return;
        }
        let was_open = self.switcher.is_open();
        // The order is frozen at the open, so a walk reads nothing: building
        // the list again would clone every window's icon on each press
        let entries = if was_open {
            Vec::new()
        } else {
            self.shell
                .recent_window_entries(self.switcher.config().max_windows())
        };
        let hold = self.held_binding_modifiers();
        match self
            .switcher
            .advance(direction, entries, hold, Instant::now())
        {
            SwitcherStep::Selected(_) => {
                if !was_open {
                    // One deadline per open, so a fast walk arms no extra
                    // wakeups and a stale one is rejected by its generation
                    self.switcher_generation = self.switcher_generation.wrapping_add(1);
                    self.switcher_reveal_pending = true;
                }
                self.refresh_switcher_overlay();
            }
            SwitcherStep::Committed(target) => {
                self.focus_view(target);
            }
            SwitcherStep::Refused => {
                debug!("declined a recent-windows step with nothing else to select");
            }
        }
    }

    /// Whether the desktop is in a state a switcher may be opened over
    fn recent_windows_may_open(&self) -> bool {
        if self.pointer.is_grabbed() {
            debug!("declined to open the recent-windows switcher under a pointer grab");
            return false;
        }
        let sliding = self
            .shell
            .selected_output_name()
            .is_some_and(|output| self.shell.workspace_transition_paces_output(output));
        if sliding {
            debug!("declined to open the recent-windows switcher during a workspace transition");
            return false;
        }
        true
    }

    /// Records that the focused window received input of its own. A window the
    /// user typed into is recently used however briefly it was focused
    pub(crate) fn record_focus_input(&mut self) {
        self.shell.record_focus_input();
    }

    /// Closes the switcher without changing focus. Every path that can lose the
    /// modifier release ends here
    pub(crate) fn cancel_recent_windows(&mut self, reason: SwitcherCancel) {
        if !self.switcher.cancel(reason) {
            self.switcher_reveal_pending = false;
            return;
        }
        self.switcher_reveal_pending = false;
        self.hide_switcher_overlay();
    }

    /// Re-checks, once per event-loop turn, that the desktop is still in a
    /// state a switcher may exist in. It is a fold over live state rather than
    /// a hook per event, so a client crash, a grab, a shortcuts-inhibit change
    /// and a session pause all converge without a cleanup path of their own
    pub(crate) fn refresh_recent_windows(&mut self, rendering_active: bool) {
        if !self.switcher.is_open() {
            return;
        }
        if !rendering_active {
            self.cancel_recent_windows(SwitcherCancel::SessionDeactivated);
            return;
        }
        if self.pointer.is_grabbed() {
            self.cancel_recent_windows(SwitcherCancel::PointerGrab);
            return;
        }
        if self.shortcuts_inhibited_for_keyboard_focus() {
            self.cancel_recent_windows(SwitcherCancel::ShortcutsInhibited);
            return;
        }
        for id in self.switcher.stale_views(|id| self.shell.can_focus(id)) {
            self.forget_recent_window(id);
        }
        if self.switcher.is_open() && self.switcher.hold_released(self.held_binding_modifiers()) {
            self.commit_recent_windows();
        }
    }

    /// The modifiers that opened the switcher are all released, so its
    /// selection becomes the focus. It is asked once per turn from the fold
    /// above rather than from the key event, because a modifier held through a
    /// keymap swap or a virtual keyboard never reaches the physical dispatcher
    fn commit_recent_windows(&mut self) {
        let Some((selected, drawn)) = self.switcher.commit() else {
            return;
        };
        self.switcher_reveal_pending = false;
        if drawn {
            self.hide_switcher_overlay();
        }
        if let Some(selected) = selected {
            self.focus_view(selected);
        }
    }

    /// A window the switcher was offering has gone
    pub(crate) fn forget_recent_window(&mut self, id: ViewId) {
        if !self.switcher.forget_view(id) {
            return;
        }
        if self.switcher.is_exhausted() {
            self.cancel_recent_windows(SwitcherCancel::Empty);
            return;
        }
        self.refresh_switcher_overlay();
    }

    /// A reload replaces the behavior and appearance, and closes a live
    /// switcher: its frozen order and its held modifiers were both taken under
    /// the previous configuration
    pub(crate) fn replace_recent_windows_config(
        &mut self,
        config: &sweets_config::RecentWindowsConfig,
    ) {
        if !self.switcher.replace_config(config) {
            return;
        }
        self.switcher_overlay.replace_style(config);
        self.cancel_recent_windows(SwitcherCancel::ConfigReload);
        self.shell.replace_focus_debounce(config.debounce());
    }

    /// The delay the overlay is held back for, so a quick tap commits without
    /// ever drawing it
    pub(crate) fn take_switcher_reveal_deadline(&mut self) -> Option<(u64, Duration)> {
        if !self.switcher_reveal_pending {
            return None;
        }
        self.switcher_reveal_pending = false;
        let deadline = self.switcher.reveal_deadline()?;
        Some((
            self.switcher_generation,
            deadline.saturating_duration_since(Instant::now()),
        ))
    }

    pub(crate) fn handle_switcher_reveal_timeout(&mut self, generation: u64) {
        if generation != self.switcher_generation {
            return;
        }
        if !self.switcher.reveal(Instant::now()) {
            return;
        }
        self.refresh_switcher_overlay();
    }

    /// Output topology or scale changed under a live panel
    pub(crate) fn switcher_outputs_changed(&mut self) {
        self.switcher_overlay.outputs_changed();
    }

    pub(crate) fn take_switcher_render_request(&mut self) -> Option<SwitcherRequest> {
        let outputs = self
            .outputs
            .iter()
            .map(|output| {
                output_spec(
                    output.output.name(),
                    output.output.current_location(),
                    output.size,
                    output.output.current_scale().fractional_scale(),
                )
            })
            .collect::<Vec<_>>();
        self.switcher_overlay.take_render_request(&outputs)
    }

    pub(crate) fn retry_switcher_render(&mut self) {
        self.switcher_overlay.retry_render();
    }

    pub(crate) fn apply_switcher_result(&mut self, result: SwitcherResult) {
        if self.switcher_overlay.apply(result) {
            self.redraw_requested = true;
        }
    }

    fn refresh_switcher_overlay(&mut self) {
        let Some((entries, selected)) = self.switcher.content() else {
            return;
        };
        let content = SwitcherContent::new(entries, selected, self.switcher.config().icon_size());
        let Some(output) = self.shell.selected_output_name().map(str::to_owned) else {
            return;
        };
        if self.switcher_overlay.show(Some((content, output))) {
            self.redraw_requested = true;
        }
    }

    fn hide_switcher_overlay(&mut self) {
        if self.switcher_overlay.show(None) {
            self.redraw_requested = true;
        }
    }

    /// The modifiers physically held right now
    fn held_binding_modifiers(&self) -> sweets_config::BindingModifiers {
        crate::input::binding_modifiers_for(&self.keyboard().modifier_state())
    }
}
