//! Pinging a window's client when it is asked to close, marking a client that
//! does not answer and ending a client's process on request

mod process;
mod tracker;

use std::{collections::HashMap, time::Duration};

use smithay::{
    reexports::wayland_server::{Client, backend::ClientId},
    utils::SERIAL_COUNTER,
    wayland::shell::xdg::ShellClient,
};
use tracing::{debug, info, warn};

use crate::{desktop::ViewId, shell::ViewKind};

pub(crate) use process::ClientProcess;
use process::ProcessSignal;
pub(crate) use tracker::PING_TIMEOUT;
use tracker::PingTracker;

use super::{State, client::ConnectionData};

/// how long a terminated process has to exit before it is killed
pub(crate) const TERMINATE_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub(crate) struct Responsiveness {
    pings: PingTracker<ClientId>,
    terminations: HashMap<ClientId, Termination>,
    next_termination: u64,
    termination_deadlines: Vec<(ClientId, u64)>,
}

#[derive(Debug)]
struct Termination {
    generation: u64,
    process: ClientProcess,
    client: Client,
    app_id: Option<String>,
}

/// the Wayland client a shell client belongs to, recorded when it is pinged
/// because a pong names only the xdg_wm_base
struct PingOwner(ClientId);

/// what a force close did, or why it refused
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ForceCloseOutcome {
    Terminated {
        pid: i32,
    },
    AlreadyTerminating {
        pid: i32,
    },
    NoWindow,
    /// every X11 window shares the Xwayland connection, so its process is
    /// not the window's
    X11,
    NoProcess,
    Compositor,
    SignalFailed {
        pid: i32,
        errno: i32,
    },
}

impl ForceCloseOutcome {
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::Terminated { .. } => "SIGTERM sent to the window's process",
            Self::AlreadyTerminating { .. } => "the window's process is already being terminated",
            Self::NoWindow => "no window to force close",
            Self::X11 => "force close is refused for X11 windows, which share one Xwayland process",
            Self::NoProcess => "the window's client has no process handle",
            Self::Compositor => "the window's client is the compositor itself",
            Self::SignalFailed { .. } => "signalling the window's process failed",
        }
    }
}

impl State {
    pub(crate) fn ping_view_owner(&mut self, id: ViewId) {
        let Some(owner) = self.shell.view_owner(id) else {
            return;
        };
        let (Some(toplevel), Some(client)) = (owner.toplevel, owner.client) else {
            return;
        };
        let client_id = client.id();
        if !self.responsiveness.pings.may_ping(&client_id) {
            return;
        }
        let shell_client = toplevel.client();
        if let Err(error) = shell_client.with_data(|data| {
            data.insert_if_missing_threadsafe(|| PingOwner(client_id.clone()));
        }) {
            debug!(?error, "not pinging a dead shell client");
            return;
        }
        match shell_client.send_ping(SERIAL_COUNTER.next_serial()) {
            Ok(()) => {
                self.responsiveness.pings.sent(client_id);
                debug!(view = id.number(), "pinged the client of a closing window");
            }
            Err(error) => debug!(
                view = id.number(),
                ?error,
                "did not ping the closing window"
            ),
        }
    }

    pub(crate) fn handle_client_pong(&mut self, client: ShellClient) {
        let Ok(Some(client_id)) =
            client.with_data(|data| data.get::<PingOwner>().map(|owner| owner.0.clone()))
        else {
            return;
        };
        if self.responsiveness.pings.answered(&client_id)
            && self.shell.set_client_unresponsive(&client_id, false)
        {
            info!("unresponsive client answered its ping again");
            self.redraw_requested = true;
        }
    }

    pub(crate) fn take_ping_deadlines(&mut self) -> Vec<(ClientId, u64)> {
        self.responsiveness.pings.take_deadlines()
    }

    pub(crate) fn handle_ping_timeout(&mut self, client: ClientId, generation: u64) {
        if !self.client_is_alive(&client) || !self.responsiveness.pings.expired(&client, generation)
        {
            return;
        }
        let marked = self.shell.set_client_unresponsive(&client, true);
        info!(
            timeout_ms = PING_TIMEOUT.as_millis(),
            marked, "client did not answer its ping; marking its windows unresponsive"
        );
        self.redraw_requested |= marked;
    }

    pub(crate) fn force_close_focused_window(&mut self) -> ForceCloseOutcome {
        if self.is_session_locked() {
            return ForceCloseOutcome::NoWindow;
        }
        match self.shell.focused_view() {
            Some(id) => self.force_close_view(id),
            None => ForceCloseOutcome::NoWindow,
        }
    }

    /// sends SIGTERM to the process that owns the view's client
    pub(crate) fn force_close_view(&mut self, id: ViewId) -> ForceCloseOutcome {
        if self.is_session_locked() {
            return ForceCloseOutcome::NoWindow;
        }
        let outcome = self.try_force_close(id);
        match outcome {
            ForceCloseOutcome::Terminated { .. } => {}
            ForceCloseOutcome::SignalFailed { pid, errno } => {
                warn!(
                    view = id.number(),
                    pid, errno, "force close could not signal the window's process"
                );
            }
            refused => debug!(view = id.number(), ?refused, "force close refused"),
        }
        outcome
    }

    fn try_force_close(&mut self, id: ViewId) -> ForceCloseOutcome {
        let Some(owner) = self.shell.view_owner(id) else {
            return ForceCloseOutcome::NoWindow;
        };
        if owner.kind == ViewKind::X11 {
            return ForceCloseOutcome::X11;
        }
        let Some(client) = owner.client else {
            return ForceCloseOutcome::NoWindow;
        };
        let client_id = client.id();
        let Some(process) = client
            .get_data::<ConnectionData>()
            .and_then(|data| data.process.as_ref())
        else {
            return ForceCloseOutcome::NoProcess;
        };
        if process.is_compositor() {
            return ForceCloseOutcome::Compositor;
        }
        let pid = process.pid();
        if self.responsiveness.terminations.contains_key(&client_id) {
            return ForceCloseOutcome::AlreadyTerminating { pid };
        }
        let process = match process.try_clone() {
            Ok(process) => process,
            Err(error) => {
                return ForceCloseOutcome::SignalFailed {
                    pid,
                    errno: error.raw_os_error().unwrap_or_default(),
                };
            }
        };
        if let Err(errno) = process.signal(ProcessSignal::Terminate) {
            return ForceCloseOutcome::SignalFailed {
                pid,
                errno: errno.raw_os_error(),
            };
        }
        info!(
            view = id.number(),
            app_id = owner.app_id.as_deref().unwrap_or(""),
            pid,
            signal = ProcessSignal::Terminate.name(),
            "force closing window"
        );
        let responsiveness = &mut self.responsiveness;
        responsiveness.next_termination += 1;
        let generation = responsiveness.next_termination;
        responsiveness.terminations.insert(
            client_id.clone(),
            Termination {
                generation,
                process,
                client,
                app_id: owner.app_id,
            },
        );
        responsiveness
            .termination_deadlines
            .push((client_id, generation));
        ForceCloseOutcome::Terminated { pid }
    }

    pub(crate) fn take_force_close_deadlines(&mut self) -> Vec<(ClientId, u64)> {
        std::mem::take(&mut self.responsiveness.termination_deadlines)
    }

    pub(crate) fn handle_force_close_timeout(&mut self, client: ClientId, generation: u64) {
        if self
            .responsiveness
            .terminations
            .get(&client)
            .is_none_or(|termination| termination.generation != generation)
        {
            return;
        }
        let Some(termination) = self.responsiveness.terminations.remove(&client) else {
            return;
        };
        let pid = termination.process.pid();
        let app_id = termination.app_id.as_deref().unwrap_or("");
        // a client that has disconnected is on its way out and killing it
        // then could take down a process that is saving its work
        if termination
            .client
            .get_credentials(&self.display_handle)
            .is_err()
        {
            info!(pid, app_id, "force-closed client exited after SIGTERM");
            return;
        }
        match termination.process.signal(ProcessSignal::Kill) {
            Ok(()) => info!(
                pid,
                app_id,
                grace_ms = TERMINATE_GRACE.as_millis(),
                signal = ProcessSignal::Kill.name(),
                "force-closed client ignored SIGTERM; killing it"
            ),
            Err(errno) => warn!(
                pid,
                app_id,
                errno = errno.raw_os_error(),
                "could not kill force-closed client"
            ),
        }
    }

    /// forgets every client that has disconnected
    pub(in crate::protocol) fn prune_responsiveness(&mut self) {
        let handle = self.display_handle.backend_handle();
        self.responsiveness
            .pings
            .retain(|client| handle.get_client_data(client.clone()).is_ok());
    }

    fn client_is_alive(&self, client: &ClientId) -> bool {
        self.display_handle
            .backend_handle()
            .get_client_data(client.clone())
            .is_ok()
    }
}
