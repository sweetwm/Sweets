use std::{ffi::OsStr, process::Command, time::Duration};

use tracing::info;

use super::{ProcessLauncher, ProcessTag};
use crate::session::terminal::{SelectedTerminal, TerminalRequest};

impl ProcessLauncher {
    pub(crate) fn terminal_request(&self) -> TerminalRequest {
        let mut query = Command::new("xdg-terminal-exec");
        self.configure(&mut query, None);
        let path = query
            .get_envs()
            .find(|(name, _)| *name == OsStr::new("PATH"))
            .map_or_else(
                || std::env::var_os("PATH"),
                |(_, value)| value.map(Into::into),
            );
        TerminalRequest {
            query,
            path,
            allow_x11: self.x11_display.is_some(),
        }
    }

    pub(crate) fn launch_terminal(
        &mut self,
        selected: SelectedTerminal,
        token: Option<&str>,
        queued_for: Duration,
    ) -> bool {
        let mut command = Command::new(&selected.program);
        command.args(selected.arguments);
        self.configure(&mut command, Some(ProcessTag::Ordinary));
        if let Some(token) = token {
            command
                .env("XDG_ACTIVATION_TOKEN", token)
                .env("DESKTOP_STARTUP_ID", token);
        }
        let Some(process) =
            Self::start(command, selected.program.as_os_str(), ProcessTag::Ordinary)
        else {
            return false;
        };
        info!(command = %selected.program.display(), pid = process.pid,
            queue_us = queued_for.as_micros(), "launched automatically selected terminal");
        self.children.push(process);
        true
    }
}
