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

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SpecialPresentation {
    pub(super) output_name: String,
    pub(super) bounds: LayoutRect,
}

pub(super) struct ActiveResizeTransaction {
    pub(super) generation: u64,
    pub(super) barrier: Barrier,
    pub(super) topology_changed: bool,
    pub(super) targets: Vec<(ViewId, PresentedTarget)>,
    pub(super) order: Vec<ViewId>,
    pub(super) focus: Option<ViewId>,
    pub(super) special: Vec<ViewId>,
    pub(super) special_overlay: Option<SpecialPresentation>,
    /// Participants whose pending commit has not yet satisfied the fence.
    pub(super) waiting: Vec<super::readiness::ConfigureParticipant>,
    /// Participants whose pending commit satisfied the fence but whose surface
    /// state Smithay has not applied yet. A pre-commit hook observes pending
    /// state, and another blocker on the same commit (an explicit-sync acquire
    /// point, or this transaction's own barrier) can defer its application past
    /// the next render, so the renderer must not sample them until they land.
    pub(super) applying: Vec<super::readiness::ConfigureParticipant>,
    /// Every participant has satisfied its fence, the barrier is signaled and
    /// the blocked clients are queued for release. Only the applied commits
    /// remain outstanding.
    pub(super) staged: bool,
    pub(super) blocked_clients: BlockedClients,
    pub(super) layout_reposition: super::super::relayout::LayoutRepositionPolicy,
}

#[derive(Default)]
pub(super) struct BlockedClients(Vec<Client>);

impl BlockedClients {
    pub(super) fn record(&mut self, client: Client) -> bool {
        record_unique(&mut self.0, client)
    }

    fn merge(&mut self, clients: Self) {
        for client in clients.0 {
            self.record(client);
        }
    }

    fn into_clients(self) -> Vec<Client> {
        self.0
    }
}

fn record_unique<T: PartialEq>(owners: &mut Vec<T>, owner: T) -> bool {
    if owners.contains(&owner) {
        return false;
    }
    owners.push(owner);
    true
}

pub(crate) struct ResizeTransactions {
    pub(super) active: Option<ActiveResizeTransaction>,
    pub(super) queued: bool,
    /// A map arrived while an opening transform still owned the visual source.
    /// Keep the current resize running and capture the newest topology only
    /// after that outer transform has completed.
    pub(super) deferred_map_capture: bool,
    pub(super) interactive_resize_pending: bool,
    pub(super) queued_barrier: Option<Barrier>,
    pub(super) queued_blocked_clients: BlockedClients,
    pub(super) deferred_configure: bool,
    pub(super) presented_order: Option<Vec<ViewId>>,
    pub(super) presented_maximized: Option<Vec<ViewId>>,
    pub(super) presented_focus: Option<Option<ViewId>>,
    pub(super) presented_special: Option<Vec<ViewId>>,
    pub(super) presented_special_overlay: Option<Option<SpecialPresentation>>,
    next_generation: u64,
    pub(super) timer_update: ResizeTransactionTimerUpdate,
    released_clients: BlockedClients,
}

impl Default for ResizeTransactions {
    fn default() -> Self {
        Self {
            active: None,
            queued: false,
            deferred_map_capture: false,
            interactive_resize_pending: false,
            queued_barrier: None,
            queued_blocked_clients: BlockedClients::default(),
            deferred_configure: false,
            presented_order: None,
            presented_maximized: None,
            presented_focus: None,
            presented_special: None,
            presented_special_overlay: None,
            next_generation: 1,
            timer_update: ResizeTransactionTimerUpdate::Unchanged,
            released_clients: BlockedClients::default(),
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
        self.queue_latest_with_blocker(None);
    }

    pub(super) fn queue_latest_with_blocker(&mut self, client: Option<Client>) -> Barrier {
        self.queued = true;
        if let Some(client) = client {
            self.queued_blocked_clients.record(client);
        }
        self.queued_barrier
            .get_or_insert_with(|| Barrier::new(false))
            .clone()
    }

    pub(super) fn queued_barrier(&mut self) -> Barrier {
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

    pub(super) fn release_clients(&mut self, clients: BlockedClients) {
        self.released_clients.merge(clients);
    }

    pub(super) fn take_released_clients(&mut self) -> Vec<Client> {
        std::mem::take(&mut self.released_clients).into_clients()
    }
}

#[cfg(test)]
mod tests {
    use smithay::wayland::compositor::Barrier;

    use super::{ResizeTransactions, record_unique};

    #[derive(Clone, Copy, Eq, PartialEq)]
    struct SimulatedClient(u8);

    #[test]
    fn shared_client_blockers_wait_for_signal_and_release_once() {
        let mut release_owners = Vec::new();
        let barrier = Barrier::new(false);

        // Two roots owned by the same client can both commit behind this barrier.
        assert!(record_unique(&mut release_owners, SimulatedClient(7)));
        assert!(!record_unique(&mut release_owners, SimulatedClient(7)));

        assert!(!barrier.is_signaled());
        barrier.signal();
        assert_eq!(std::mem::take(&mut release_owners).len(), 1);
        assert!(release_owners.is_empty());
    }

    #[test]
    fn rapid_transactions_share_one_latest_barrier() {
        let mut transactions = ResizeTransactions::default();

        transactions.queue_latest();
        let first = transactions.queued_barrier();
        transactions.queue_latest();
        let second = transactions.queued_barrier();

        assert_eq!(first, second);
        assert!(transactions.queued);
        assert!(!first.is_signaled());
    }

    #[test]
    fn deferred_map_capture_is_independent_from_the_latest_barrier() {
        let mut transactions = ResizeTransactions {
            deferred_map_capture: true,
            ..ResizeTransactions::default()
        };
        transactions.queue_latest();

        assert!(transactions.deferred_map_capture);
        assert!(transactions.queued);
        assert!(!transactions.queued_barrier().is_signaled());
    }
}
