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

/// One held-presentation transition, in whichever phase it currently occupies.
///
/// A transition fences its participants, hands off, then animates them toward
/// the target. Those phases are strictly sequential - a measured run installed
/// twenty-six visual phases and never began a protocol round while one was
/// live - so they share one slot. Holding them apart in two fields left that
/// sequencing as an emergent property that nothing enforced; one slot makes an
/// overlap unrepresentable.
pub(super) enum Transition {
    /// Fencing participants. Nothing it has produced has reached the renderer.
    Protocol(ProtocolTransition),
    /// Handed off. Its members are animating toward the target.
    Visual(super::super::relayout::RelayoutBatch),
}

impl Transition {
    pub(super) const fn as_protocol(&self) -> Option<&ProtocolTransition> {
        match self {
            Self::Protocol(protocol) => Some(protocol),
            Self::Visual(_) => None,
        }
    }

    pub(super) const fn as_protocol_mut(&mut self) -> Option<&mut ProtocolTransition> {
        match self {
            Self::Protocol(protocol) => Some(protocol),
            Self::Visual(_) => None,
        }
    }

    pub(super) const fn as_visual(&self) -> Option<&super::super::relayout::RelayoutBatch> {
        match self {
            Self::Visual(batch) => Some(batch),
            Self::Protocol(_) => None,
        }
    }

    pub(super) const fn as_visual_mut(
        &mut self,
    ) -> Option<&mut super::super::relayout::RelayoutBatch> {
        match self {
            Self::Visual(batch) => Some(batch),
            Self::Protocol(_) => None,
        }
    }
}

pub(super) struct ProtocolTransition {
    pub(super) generation: u64,
    pub(super) barrier: Barrier,
    pub(super) topology_changed: bool,
    /// Per-view destination geometry. Appearance is resolved at handoff.
    pub(super) targets: Vec<(ViewId, PresentedTarget)>,
    /// Membership the desktop is moving toward.
    pub(super) target: super::scene::TargetMembership,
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

impl ProtocolTransition {
    /// Moves one participant from waiting to applying.
    ///
    /// A pre-commit hook proves only that the *pending* state covers the
    /// target; Smithay applies it once every blocker on that commit clears.
    /// The participant is therefore tracked until its commit lands, and it
    /// never travels back to waiting.
    pub(super) fn satisfy_pending(
        &mut self,
        view_id: ViewId,
        evidence: super::super::view::CommitEvidence,
    ) -> Option<super::super::view::ConfigureFence> {
        let index = self.waiting.iter().position(|participant| {
            participant.view_id == view_id && participant.is_ready(evidence)
        })?;
        let participant = self.waiting.remove(index);
        let fence = participant.fence;
        self.applying.push(participant);
        Some(fence)
    }

    /// Retires a participant whose applied commit satisfies its fence.
    pub(super) fn retire_applied(
        &mut self,
        view_id: ViewId,
        evidence: super::super::view::CommitEvidence,
    ) -> bool {
        let Some(index) = self.applying.iter().position(|participant| {
            participant.view_id == view_id && participant.is_ready(evidence)
        }) else {
            return false;
        };
        self.applying.remove(index);
        true
    }

    pub(super) fn waiting_is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    pub(super) fn waiting_len(&self) -> usize {
        self.waiting.len()
    }

    pub(super) fn applying_len(&self) -> usize {
        self.applying.len()
    }

    /// Signals the barrier and hands back the clients whose commits it held.
    ///
    /// Only valid once nothing is waiting: staging early would release a
    /// blocked client before the round it belongs to is complete.
    pub(super) fn stage(&mut self) -> Option<BlockedClients> {
        if !self.waiting.is_empty() {
            return None;
        }
        self.staged = true;
        self.barrier.signal();
        Some(std::mem::take(&mut self.blocked_clients))
    }

    /// True once the barrier is signaled but some participant's commit has not
    /// been applied yet. See `ShellState::presentation_swap_is_incomplete`.
    pub(super) fn swap_is_incomplete(&self) -> bool {
        super::readiness::staged_swap_is_incomplete(self.staged, self.applying.len())
    }

    /// A staged round hands off only once every applied commit has landed.
    pub(super) fn is_ready_for_handoff(&self) -> bool {
        super::readiness::staged_handoff_is_ready(
            self.staged,
            self.waiting.len(),
            self.applying.len(),
        )
    }

    /// Every participant still pacing its held output, waiting or applying.
    pub(super) fn pacing_participants(
        &self,
    ) -> impl Iterator<Item = &super::readiness::ConfigureParticipant> {
        self.waiting.iter().chain(self.applying.iter())
    }

    /// Drops a destroyed view from every part of the round together.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.waiting
            .retain(|participant| participant.view_id != view_id);
        self.applying
            .retain(|participant| participant.view_id != view_id);
        self.targets.retain(|(id, _)| *id != view_id);
        self.target.forget(view_id, replacement_focus);
    }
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

/// Everything the desktop is presenting, and everything moving it.
///
/// These members have three genuinely different lifetimes, and naming them
/// together is the point rather than a compromise. The held sample lives while
/// a chain holds the desktop and is released when it drains. An outgoing image
/// is released by its barrier, which a superseded round hands to its successor,
/// so it can outlive the round that created it. A group transition is created
/// at a handoff and runs to its own endpoint. Collapsing three lifetimes into
/// one value would hide that; collecting them behind one owner means the
/// questions asked of all three - who holds the presentation, what settles it,
/// what is on screen - are answered in one place and cannot miss a member.
pub(crate) struct Presentation {
    pub(super) active: Option<Transition>,
    pub(super) queued: bool,
    /// A map arrived while an opening transform still owned the visual source.
    /// Keep the current resize running and capture the newest topology only
    /// after that outer transform has completed.
    pub(super) deferred_map_capture: bool,
    pub(super) interactive_resize_pending: bool,
    pub(super) queued_barrier: Option<Barrier>,
    pub(super) queued_blocked_clients: BlockedClients,
    pub(super) deferred_configure: bool,
    /// The complete last presented sample: the held global half and every
    /// view's presented geometry. See [`super::scene::PresentedScene`] for why
    /// both halves are one value.
    pub(super) presented: super::scene::PresentedScene,
    /// Renderer-owned images of windows that have left the scene, each held
    /// until the barrier that replaces it is ready.
    pub(in crate::shell) outgoing: Vec<crate::shell::OutgoingPresentation>,
    /// Numbered workspace slides, at most one per output, and the switches
    /// waiting for a handoff to start one.
    pub(in crate::shell) workspaces: Vec<crate::shell::workspace_transition::WorkspaceTransition>,
    pub(in crate::shell) pending_workspaces:
        Vec<crate::shell::workspace_transition::WorkspaceSwitchIntent>,
    /// The special workspace overlay, and the toggle waiting to start one.
    pub(in crate::shell) special:
        Option<crate::shell::special_workspace_transition::SpecialWorkspaceTransition>,
    pub(in crate::shell) pending_special:
        Option<crate::shell::special_workspace_transition::SpecialWorkspaceIntent>,
    /// One sequence for every transition generation the desktop issues.
    pub(in crate::shell) next_transition_generation: crate::animation::TransitionGeneration,
    next_generation: u64,
    pub(super) timer_update: ResizeTransactionTimerUpdate,
    released_clients: BlockedClients,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            active: None,
            queued: false,
            deferred_map_capture: false,
            interactive_resize_pending: false,
            queued_barrier: None,
            queued_blocked_clients: BlockedClients::default(),
            deferred_configure: false,
            presented: super::scene::PresentedScene::default(),
            outgoing: Vec::new(),
            workspaces: Vec::new(),
            pending_workspaces: Vec::new(),
            special: None,
            pending_special: None,
            next_transition_generation: crate::animation::TransitionGeneration::FIRST,
            next_generation: 1,
            timer_update: ResizeTransactionTimerUpdate::Unchanged,
            released_clients: BlockedClients::default(),
        }
    }
}

impl Presentation {
    /// True while a protocol round is fencing. The visual phase that follows
    /// handoff deliberately does not count: nineteen callers use this to decide
    /// whether to queue rather than start another round, and an animation must
    /// not block that.
    pub(crate) fn is_active(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|transition| matches!(transition, super::state::Transition::Protocol(_)))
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

    use super::{Presentation, record_unique};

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
        let mut transactions = Presentation::default();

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
        let mut transactions = Presentation {
            deferred_map_capture: true,
            ..Presentation::default()
        };
        transactions.queue_latest();

        assert!(transactions.deferred_map_capture);
        assert!(transactions.queued);
        assert!(!transactions.queued_barrier().is_signaled());
    }
}
