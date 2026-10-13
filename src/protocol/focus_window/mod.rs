use std::sync::Arc;

use sweets_config::RuleMatcher;
use tracing::debug;

use super::State;

mod cycle;
pub(super) use cycle::WindowCycle;

impl State {
    pub(crate) fn focus_matching_window(&mut self, matcher: Arc<RuleMatcher>) -> bool {
        if self.is_session_locked() {
            return false;
        }
        let matches = self.shell.matching_windows(&matcher);
        let focused = self.shell.focused_view();
        let mut cycle = self.window_cycle.take().unwrap_or_default();
        let Some(target) = cycle.select(matcher, matches, focused) else {
            return false;
        };
        debug!(
            window = target.number(),
            "focus_window selected a matching window"
        );
        // Activation clears any earlier cycle; retain this one's order after focus settles.
        self.focus_view(target, crate::shell::CoverPolicy::Exit);
        cycle.focused = self.shell.focused_view();
        self.window_cycle = Some(cycle);
        true
    }
}
