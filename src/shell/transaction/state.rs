use std::{collections::BTreeMap, time::Duration};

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
    pub(super) confined: bool,
    pub(super) maximized_to_edges: bool,
    pub(super) tabs: Option<crate::desktop::TabBar>,
}

pub(super) struct KeyboardOutputMove {
    pub(super) source: String,
    pub(super) destination: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SpecialPresentation {
    pub(super) output_name: String,
    pub(super) bounds: LayoutRect,
}

pub(super) enum Transition {
    Protocol(ProtocolTransition),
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
    pub(super) hidden_departures: Vec<ViewId>,
    pub(super) targets: Vec<(ViewId, PresentedTarget)>,
    pub(super) target: super::scene::TargetMembership,
    pub(super) waiting: Vec<super::readiness::ConfigureParticipant>,
    pub(super) applying: Vec<super::readiness::ConfigureParticipant>,
    pub(super) unfenced: Vec<ViewId>,
    pub(super) staged: bool,
    pub(super) blocked_clients: BlockedClients,
    pub(super) layout_reposition: super::super::relayout::LayoutRepositionPolicy,
    pub(super) keyboard_output_moves: BTreeMap<ViewId, KeyboardOutputMove>,
}

impl ProtocolTransition {
    /// how one view takes part in this round, for the coverage probe
    pub(super) fn role_of(
        &self,
        view_id: ViewId,
    ) -> (&'static str, Option<super::super::view::ConfigureFence>) {
        let fence = |list: &[super::readiness::ConfigureParticipant]| {
            list.iter()
                .find(|participant| participant.view_id == view_id)
                .map(|participant| participant.fence)
        };
        if let Some(fence) = fence(&self.waiting) {
            return ("waiting", Some(fence));
        }
        if let Some(fence) = fence(&self.applying) {
            return ("applying", Some(fence));
        }
        if self.unfenced.contains(&view_id) {
            return ("unfenced", None);
        }
        ("none", None)
    }

    /// moves one participant from waiting to applying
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

    /// retires a participant whose applied commit satisfies its fence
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

    /// signals the barrier and hands back the clients whose commits it held
    pub(super) fn stage(&mut self) -> Option<BlockedClients> {
        if !self.waiting.is_empty() {
            return None;
        }
        self.staged = true;
        self.barrier.signal();
        Some(std::mem::take(&mut self.blocked_clients))
    }

    /// true once the barrier is signaled but some participant's commit has not
    /// been applied yet
    pub(super) fn swap_is_incomplete(&self) -> bool {
        super::readiness::staged_swap_is_incomplete(self.staged, self.applying.len())
    }

    /// staged round hands off only once every applied commit has landed
    pub(super) fn is_ready_for_handoff(&self) -> bool {
        super::readiness::staged_handoff_is_ready(
            self.staged,
            self.waiting.len(),
            self.applying.len(),
        )
    }

    /// every participant still pacing its output, waiting or applying
    pub(super) fn pacing_participants(
        &self,
    ) -> impl Iterator<Item = &super::readiness::ConfigureParticipant> {
        self.waiting.iter().chain(self.applying.iter())
    }

    /// output this round is moving a participant to
    pub(super) fn target_output(&self, view_id: ViewId) -> Option<&str> {
        self.targets
            .iter()
            .find(|(id, _)| *id == view_id)
            .map(|(_, target)| target.output_name.as_str())
    }

    /// moves the destination of every participant on an output whose global position changed
    pub(super) fn shift_output(&mut self, output_name: &str, by: (i32, i32)) {
        for (_, target) in &mut self.targets {
            if target.output_name == output_name {
                target.outer.shift(by);
                target.content.shift(by);
            }
        }
        self.target.shift_output(output_name, by);
    }

    /// drops destroyed view from every part of the round together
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

/// everything the desktop is presenting, and everything moving it
pub(crate) struct Presentation {
    pub(super) active: Option<Transition>,
    pub(super) queued: bool,
    pub(super) pending_keyboard_output_moves: BTreeMap<ViewId, KeyboardOutputMove>,
    pub(super) interactive_resize_pending: bool,
    pub(super) queued_barrier: Option<Barrier>,
    pub(super) queued_blocked_clients: BlockedClients,
    pub(super) deferred_configure: bool,
    pub(super) presented: super::scene::PresentedScene,
    pub(in crate::shell) outgoing: Vec<crate::shell::OutgoingPresentation>,
    pub(in crate::shell) workspaces: Vec<crate::shell::transition::workspace::WorkspaceTransition>,
    pub(in crate::shell) pending_workspaces:
        Vec<crate::shell::transition::workspace::WorkspaceSwitchIntent>,
    pub(in crate::shell) special:
        Option<crate::shell::transition::special::SpecialWorkspaceTransition>,
    pub(in crate::shell) overview: Option<crate::shell::overview::transition::OverviewTransition>,
    pub(in crate::shell) overview_style_override: Option<sweets_config::OverviewStyle>,
    pub(in crate::shell) pending_overview:
        Option<crate::shell::overview::transition::OverviewIntent>,
    pub(in crate::shell) pending_special:
        Option<crate::shell::transition::special::SpecialWorkspaceIntent>,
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
            pending_keyboard_output_moves: BTreeMap::new(),
            interactive_resize_pending: false,
            queued_barrier: None,
            queued_blocked_clients: BlockedClients::default(),
            deferred_configure: false,
            presented: super::scene::PresentedScene::default(),
            outgoing: Vec::new(),
            workspaces: Vec::new(),
            pending_workspaces: Vec::new(),
            special: None,
            overview: None,
            overview_style_override: None,
            pending_overview: None,
            pending_special: None,
            next_transition_generation: crate::animation::TransitionGeneration::FIRST,
            next_generation: 1,
            timer_update: ResizeTransactionTimerUpdate::Unchanged,
            released_clients: BlockedClients::default(),
        }
    }
}

impl Presentation {
    pub(crate) fn is_active(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|transition| matches!(transition, super::state::Transition::Protocol(_)))
    }

    pub(crate) fn holds_configures(&self) -> bool {
        // queued round has not installed its fences yet. Let it emit the
        // target configure after the previous renderer sample materializes
        self.is_active() || self.queued
    }

    pub(crate) fn defer_configure(&mut self) {
        self.deferred_configure = true;
    }

    pub(super) fn queue_latest(&mut self) {
        self.queue_latest_with_blocker(None);
    }

    pub(in crate::shell) fn record_keyboard_output_move(
        &mut self,
        view: ViewId,
        source: &str,
        destination: &str,
    ) {
        if source == destination {
            return;
        }
        let moves = &mut self.pending_keyboard_output_moves;
        let departure = moves
            .get(&view)
            .filter(|movement| movement.destination == source)
            .map_or(source, |movement| movement.source.as_str());
        if departure == destination {
            moves.remove(&view);
        } else {
            let movement = KeyboardOutputMove {
                source: departure.to_owned(),
                destination: destination.to_owned(),
            };
            moves.insert(view, movement);
        }
    }

    pub(super) fn queue_latest_with_blocker(&mut self, client: Option<Client>) -> Barrier {
        self.queued = true;
        if let Some(client) = client {
            self.queued_blocked_clients.record(client);
        }
        self.queued_barrier()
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

        // two roots owned by the same client can both commit behind this barrier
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
}
