mod preview;

use std::time::{Duration, Instant};

use tracing::debug;

use super::State;
use crate::{
    desktop::{CycleDirection, ViewId},
    notify::{SwitcherContent, SwitcherRequest, SwitcherResult},
    switcher::{SwitcherCancel, SwitcherStep},
};

impl State {
    pub(crate) fn recent_windows_is_open(&self) -> bool {
        self.switcher.is_open()
    }

    pub(crate) fn close_recent_selection(&mut self) {
        if self.is_session_locked() {
            debug!("recent selection close refused while locked");
            return;
        }
        let Some(id) = self.switcher.selected() else {
            debug!("recent selection close refused without an open selection");
            return;
        };
        if !self.shell.can_focus(id) {
            debug!(
                window = id.number(),
                "recent selection close refused a stale entry"
            );
            return;
        }
        let outcome = self.close_view(id);
        debug!(
            window = id.number(),
            ?outcome,
            "recent selection close requested"
        );
    }

    /// one recent_next or recent_previous
    pub(crate) fn advance_recent_windows(
        &mut self,
        direction: CycleDirection,
        selection: sweets_config::RecentWindowsSelection,
    ) {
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
        // the order is frozen at the open, so a walk reads nothing: building
        // the list again would clone every window's icon on each press
        let entries = if was_open {
            Vec::new()
        } else {
            self.shell
                .recent_window_entries(selection, self.switcher.config().max_windows())
        };
        let hold = self.held_binding_modifiers();
        match self
            .switcher
            .advance(direction, entries, hold, Instant::now())
        {
            SwitcherStep::Selected(_) => {
                if !was_open {
                    // one deadline per open, so a fast walk arms no extra
                    // wakeups and a stale one is rejected by its generation
                    self.switcher_generation = self.switcher_generation.wrapping_add(1);
                    self.switcher_reveal_pending = true;
                }
                self.refresh_switcher_overlay();
            }
            SwitcherStep::Committed(target) => {
                self.focus_view(target, crate::shell::CoverPolicy::Exit);
            }
            SwitcherStep::Refused => {
                debug!("declined a recent-windows step with nothing else to select");
            }
        }
    }

    /// whether the desktop is in a state a switcher may be opened over
    fn recent_windows_may_open(&self) -> bool {
        if self.overview_owns_input() {
            debug!("declined to open the recent-windows switcher during Overview");
            return false;
        }
        if self.pointer.is_grabbed() {
            debug!("declined to open the recent-windows switcher under a pointer grab");
            return false;
        }
        if self.keyboard().is_grabbed() {
            debug!("declined to open the recent-windows switcher under a keyboard grab");
            return false;
        }
        let sliding = self
            .shell
            .selected_output_name()
            .is_some_and(|output| self.shell.workspace_transition_owns_output(output));
        if sliding {
            debug!("declined to open the recent-windows switcher during a workspace transition");
            return false;
        }
        true
    }

    /// records that the focused window received input of its own. A window the
    /// user typed into is recently used however briefly it was focused
    pub(crate) fn record_focus_input(&mut self) {
        self.shell.record_focus_input();
    }

    /// closes the switcher without changing focus. Every path that can lose the
    /// modifier release ends here
    pub(crate) fn cancel_recent_windows(&mut self, reason: SwitcherCancel) {
        if !self.switcher.cancel(reason) {
            self.switcher_reveal_pending = false;
            return;
        }
        self.switcher_reveal_pending = false;
        self.hide_switcher_overlay();
    }

    /// re-checks, once per event-loop turn, that the desktop is still in a state a switcher may
    /// exist in.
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
        if self.keyboard().is_grabbed() {
            self.cancel_recent_windows(SwitcherCancel::KeyboardGrab);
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

    pub(crate) fn commit_recent_windows(&mut self) {
        let Some((selected, drawn)) = self.switcher.commit() else {
            return;
        };
        self.switcher_reveal_pending = false;
        if drawn {
            self.hide_switcher_overlay();
        }
        if let Some(selected) = selected {
            self.focus_view(selected, crate::shell::CoverPolicy::Exit);
        }
    }

    /// a window the switcher was offering has gone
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

    /// the delay the overlay is held back for, so a quick tap commits without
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

    /// output topology or scale changed under a live panel
    pub(crate) fn switcher_outputs_changed(&mut self) {
        self.switcher_overlay.outputs_changed();
    }

    pub(crate) fn take_switcher_render_request(&mut self) -> Option<SwitcherRequest> {
        let outputs = self
            .inset_output_specs()
            .into_iter()
            .map(crate::notify::IndicatorOutputSpec::available)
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
        let mut content =
            SwitcherContent::new(entries, selected, self.switcher.config().icon_size());
        if self.switcher.config().previews() {
            content.preview = entries
                .get(selected)
                .map(crate::switcher::SwitcherEntry::id);
        }
        content.theme = self.shell.icon_theme().map(str::to_owned);
        content.theme_revision = self.shell.icon_theme_revision();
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

    /// the modifiers physically held right now
    fn held_binding_modifiers(&self) -> sweets_config::BindingModifiers {
        crate::input::binding_modifiers_for(&self.keyboard().modifier_state())
    }
}
