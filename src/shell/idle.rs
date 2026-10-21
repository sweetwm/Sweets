//! idle inhibition contributed by `idle_inhibit` window rules

use sweets_config::{IdleInhibitMode, IdleInhibitState};

use super::{ShellState, View};
use crate::desktop::ViewId;

impl ShellState {
    pub(crate) fn rule_idle_inhibition(&self) -> bool {
        self.views.iter().any(|view| self.view_inhibits_idle(view))
    }

    /// whether one view's `idle_inhibit` rule is currently satisfied
    pub(super) fn view_inhibits_idle(&self, view: &View) -> bool {
        let mode = view.appearance_decision().idle_inhibit();
        mode != IdleInhibitMode::None && mode.satisfied(self.idle_inhibit_state(view.id()))
    }

    fn idle_inhibit_state(&self, id: ViewId) -> IdleInhibitState {
        IdleInhibitState::new(
            self.view_is_drawn(id, false),
            self.desktop.focused() == Some(id),
            self.desktop.is_fullscreen(id),
        )
    }
}
