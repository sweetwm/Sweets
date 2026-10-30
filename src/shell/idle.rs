//! idle inhibition contributed by window rules and temporary user choices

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

    pub(crate) fn set_window_keep_awake(&mut self, id: ViewId, enabled: bool) -> bool {
        if !self.desktop.is_mapped(id) {
            tracing::debug!(?id, "keep-awake refused: window is not mapped");
            return false;
        }
        let Some(view) = self.views.iter_mut().find(|view| view.id() == id) else {
            tracing::debug!(?id, "keep-awake refused: window was not found");
            return false;
        };
        let changed = view.keep_awake != enabled;
        view.keep_awake = enabled;
        changed
    }

    pub(crate) fn user_idle_inhibition(&self) -> bool {
        self.views
            .iter()
            .any(|view| view.keep_awake && self.view_is_drawn(view.id(), false))
    }

    fn idle_inhibit_state(&self, id: ViewId) -> IdleInhibitState {
        IdleInhibitState::new(
            self.view_is_drawn(id, false),
            self.desktop.focused() == Some(id),
            self.desktop.is_fullscreen(id),
        )
    }
}
