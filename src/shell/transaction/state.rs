use std::time::Duration;

use smithay::{reexports::wayland_server::Client, wayland::compositor::Barrier};

use crate::{desktop::ViewId, layout::LayoutRect};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResizeTransactionTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { generation: u64, delay: Duration },
}

pub(crate) enum ResizeCommitAction {
    None,
    Block(Barrier),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PresentedTarget {
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) output_name: String,
}

pub(super) struct ActiveResizeTransaction {
    pub(super) generation: u64,
    pub(super) barrier: Barrier,
    pub(super) targets: Vec<(ViewId, PresentedTarget)>,
    pub(super) order: Vec<ViewId>,
    pub(super) focus: Option<ViewId>,
    pub(super) waiting: Vec<super::readiness::ResizeParticipant>,
    pub(super) blocked_clients: Vec<Client>,
}

pub(crate) struct ResizeTransactions {
    pub(super) active: Option<ActiveResizeTransaction>,
    pub(super) queued: bool,
    pub(super) queued_barrier: Option<Barrier>,
    pub(super) queued_blocked_clients: Vec<Client>,
    pub(super) deferred_configure: bool,
    pub(super) presented_order: Option<Vec<ViewId>>,
    pub(super) presented_focus: Option<Option<ViewId>>,
    next_generation: u64,
    pub(super) timer_update: ResizeTransactionTimerUpdate,
    released_clients: Vec<Client>,
}

impl Default for ResizeTransactions {
    fn default() -> Self {
        Self {
            active: None,
            queued: false,
            queued_barrier: None,
            queued_blocked_clients: Vec::new(),
            deferred_configure: false,
            presented_order: None,
            presented_focus: None,
            next_generation: 1,
            timer_update: ResizeTransactionTimerUpdate::Unchanged,
            released_clients: Vec::new(),
        }
    }
}

impl ResizeTransactions {
    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn defer_configure(&mut self) {
        self.deferred_configure = true;
    }

    pub(super) fn queue_latest(&mut self) {
        self.queued = true;
    }

    pub(super) fn queue_latest_with_blocker(&mut self, client: Option<Client>) -> Barrier {
        self.queued = true;
        if let Some(client) = client {
            self.queued_blocked_clients.push(client);
        }
        self.queued_barrier
            .get_or_insert_with(|| Barrier::new(false))
            .clone()
    }

    pub(super) fn next_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        generation
    }

    pub(super) fn take_timer_update(&mut self) -> ResizeTransactionTimerUpdate {
        std::mem::replace(
            &mut self.timer_update,
            ResizeTransactionTimerUpdate::Unchanged,
        )
    }

    pub(super) fn release_clients(&mut self, clients: Vec<Client>) {
        self.released_clients.extend(clients);
    }

    pub(super) fn take_released_clients(&mut self) -> Vec<Client> {
        std::mem::take(&mut self.released_clients)
    }
}
