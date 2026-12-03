use tracing::debug;

use super::State;
use crate::notify::{BindingsRequest, BindingsResult};

/// why an open bindings overlay closed without the user pressing anything
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BindingsOverlayClose {
    SessionLock,
    SessionDeactivated,
}

impl BindingsOverlayClose {
    const fn reason(self) -> &'static str {
        match self {
            Self::SessionLock => "session lock",
            Self::SessionDeactivated => "session deactivated",
        }
    }
}

impl State {
    pub(crate) fn show_bindings(&mut self) {
        if self.bindings_overlay.is_open() {
            return;
        }
        if self.is_session_locked() {
            debug!("declined to show the bindings overlay while the session is locked");
            return;
        }
        let Some(output) = self.shell.selected_output_name().map(str::to_owned) else {
            debug!("declined to show the bindings overlay with no selected output");
            return;
        };
        let content = self.bindings_overlay_content();
        debug!(
            output = output.as_str(),
            rows = content.row_count(),
            mode = content.mode.as_deref().unwrap_or("default"),
            "showing the bindings overlay"
        );
        if self.bindings_overlay.show(Some((content, output))) {
            self.redraw_requested = true;
        }
    }

    pub(crate) fn note_bindings_overlay_input(&mut self) {
        self.bindings_overlay.arm_dismissal();
    }

    /// closes the list once the queued actions of the press that armed it
    /// have run, which is what lets `show_bindings` toggle
    pub(crate) fn finish_bindings_overlay_input(&mut self) {
        if !self.bindings_overlay.take_dismissal() {
            return;
        }
        debug!("closed the bindings overlay on input");
        self.hide_bindings_overlay();
    }

    /// re-checks, once per turn, that the list may still be on screen
    pub(crate) fn refresh_bindings_overlay(&mut self, rendering_active: bool) {
        if !self.bindings_overlay.is_open() {
            return;
        }
        let close = if self.is_session_locked() {
            BindingsOverlayClose::SessionLock
        } else if !rendering_active {
            BindingsOverlayClose::SessionDeactivated
        } else {
            return;
        };
        debug!(reason = close.reason(), "closed the bindings overlay");
        self.hide_bindings_overlay();
    }

    pub(crate) fn refresh_bindings_overlay_content(&mut self) {
        let Some(output) = self.bindings_overlay.output().map(str::to_owned) else {
            return;
        };
        let content = self.bindings_overlay_content();
        if self.bindings_overlay.show(Some((content, output))) {
            self.redraw_requested = true;
        }
    }

    pub(crate) fn replace_bindings_overlay_config(
        &mut self,
        style: &sweets_config::BindingsOverlayConfig,
    ) {
        self.bindings_overlay.replace_style(style);
    }

    /// output topology or scale changed. A list whose output is gone moves to
    /// the selected one
    pub(crate) fn bindings_overlay_outputs_changed(&mut self) {
        self.bindings_overlay.outputs_changed();
        let Some(output) = self.bindings_overlay.output() else {
            return;
        };
        if self
            .outputs
            .iter()
            .any(|entry| entry.output.name() == output)
        {
            return;
        }
        match self.shell.selected_output_name().map(str::to_owned) {
            Some(selected) => {
                let content = self.bindings_overlay_content();
                self.bindings_overlay.show(Some((content, selected)));
            }
            None => self.hide_bindings_overlay(),
        }
    }

    /// the config-error bar's height changed, so the list is placed again
    pub(crate) fn bindings_overlay_bar_changed(&mut self) {
        self.bindings_overlay.rerender();
    }

    pub(crate) fn take_bindings_overlay_request(&mut self) -> Option<BindingsRequest> {
        let outputs = self.inset_output_specs();
        self.bindings_overlay.take_render_request(outputs)
    }

    pub(crate) fn retry_bindings_overlay_render(&mut self) {
        self.bindings_overlay.retry_render();
    }

    pub(crate) fn apply_bindings_overlay_result(&mut self, result: BindingsResult) {
        if self.bindings_overlay.apply(result) {
            self.redraw_requested = true;
        }
    }

    fn hide_bindings_overlay(&mut self) {
        if self.bindings_overlay.show(None) {
            self.redraw_requested = true;
        }
    }
}
