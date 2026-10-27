use super::super::ShellState;

impl ShellState {
    pub(in crate::shell) fn retain_drag_strip(&mut self, gesture: crate::desktop::StripGesture) {
        self.presentation.presented.retain_drag_strip(gesture);
    }

    pub(in crate::shell) fn restore_presented_drag_strip(&mut self) {
        if let Some(gesture) = self.presentation.presented.drag_strip() {
            // Resolve a release against the source still held behind the configure fence.
            self.desktop.cancel_strip_gesture(gesture);
        }
    }

    pub(crate) fn drag_strip_waits_for_presentation(&self) -> bool {
        self.presentation.holds_configures()
    }

    pub(in crate::shell) fn drag_strip_holds_hint(&self) -> bool {
        (self.presentation.queued
            && self.pending_layout_reposition
                == super::super::relayout::LayoutRepositionPolicy::DirectManipulation)
            || self
                .presentation
                .active
                .as_ref()
                .and_then(|transition| transition.as_protocol())
                .is_some_and(|round| {
                    round.layout_reposition
                        == super::super::relayout::LayoutRepositionPolicy::DirectManipulation
                })
    }
}
