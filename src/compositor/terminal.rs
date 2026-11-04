use std::time::Instant;

use smithay::wayland::xdg_activation::XdgActivationToken;
use tracing::{debug, warn};

use super::State;
use crate::{notify::ConfigErrorBarContent, session::terminal::SelectedTerminal};

pub(super) struct PendingTerminal {
    token: Option<XdgActivationToken>,
    requested_at: Instant,
}

impl State {
    pub(super) fn request_terminal(&mut self, requested_at: Instant) {
        if self.pending_terminal.is_some() {
            debug!("terminal selection already pending");
            return;
        }
        let request = self.processes.terminal_request();
        if !self.terminal_worker.request(request) {
            self.terminal_launch_error(
                "Terminal selection is unavailable. Configure MOD+Return in sweets.lua.",
            );
            return;
        }
        self.pending_terminal = Some(PendingTerminal {
            token: self.mint_spawn_token(None),
            requested_at,
        });
    }

    pub(super) fn complete_terminal(&mut self, selected: Option<SelectedTerminal>) {
        let Some(pending) = self.pending_terminal.take() else {
            return;
        };
        let launched = if self.is_session_locked() {
            debug!("cancelled terminal selection while the session is locked");
            false
        } else if let Some(selected) = selected {
            let launched = self.processes.launch_terminal(
                selected,
                pending.token.as_ref().map(|token| token.as_str()),
                pending.requested_at.elapsed(),
            );
            if !launched {
                self.terminal_launch_error("Could not launch the selected terminal. Check the session log or configure MOD+Return in sweets.lua.");
            }
            launched
        } else {
            self.terminal_launch_error(
                "No terminal found. Install a terminal or configure MOD+Return in sweets.lua.",
            );
            false
        };
        if !launched && let Some(token) = pending.token {
            self.cancel_spawn_token(&token);
        }
    }

    pub(super) fn terminal_launch_error(&mut self, message: &str) {
        warn!(message, "automatic terminal launch failed");
        let style = self.active_config.current().notify().clone();
        self.show_config_error(ConfigErrorBarContent::terminal_error(message), &style);
    }
}
