//! who currently owns the presentation, and how each owner lets go.

use crate::desktop::ViewId;
use crate::shell::ShellState;

/// the family a capture belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum CaptureSource {
    /// an ordinary topology change: layout, resize, open, close or migration.
    Topology,
    NumberedWorkspace,
    SpecialWorkspace,
    Workspaces,
}

/// which workspace transition a handoff started, if any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum WorkspaceHandoff {
    None,
    /// a numbered workspace slid across an output.
    Numbered,
    /// the special workspace overlay appeared or left.
    Special,
}

/// one subsystem holding the presentation between settled states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum PresentationOwner {
    /// a held-presentation transaction is fencing its participants.
    Transaction,
    /// a round is coalesced behind the active one.
    QueuedTransaction,
    Opening,
    /// a held image of something that has left the scene: a closing window, a
    /// minimizing window, or a vacated tile cover.
    Outgoing,
    WorkspaceTransition,
    SpecialWorkspace,
    Overview,
    /// an interactive move overlay owns the dragged window.
    MoveOverlay,
    /// a pointer-driven tiled or floating resize owns the layout.
    InteractiveResize,
    /// a view is animating its geometry.
    GeometryMotion,
}

impl PresentationOwner {
    /// every owner, so the settle path can be driven from the same list the
    /// owner question is answered from.
    const EVERY: [Self; 10] = [
        Self::Transaction,
        Self::QueuedTransaction,
        Self::Opening,
        Self::Outgoing,
        Self::WorkspaceTransition,
        Self::SpecialWorkspace,
        Self::Overview,
        Self::MoveOverlay,
        Self::InteractiveResize,
        Self::GeometryMotion,
    ];

    /// true when this owner lets go because the desktop was told to stop
    /// animating, rather than on its own terms.
    ///
    /// a protocol round completes or reaches its deadline, and a pointer grab
    /// belongs to the user; everything else is cosmetic and settles.
    const fn settles_with_the_desktop(self) -> bool {
        match self {
            Self::Transaction
            | Self::QueuedTransaction
            | Self::MoveOverlay
            | Self::InteractiveResize => false,
            Self::Opening
            | Self::Outgoing
            | Self::WorkspaceTransition
            | Self::SpecialWorkspace
            | Self::Overview
            | Self::GeometryMotion => true,
        }
    }

    /// true when a person is holding the presentation through physical input.
    ///
    /// direct manipulation has no bounded duration by design: the grab lasts
    /// as long as the user drags, so it is never evidence of a stuck desktop.
    pub(in crate::shell) const fn is_direct_manipulation(self) -> bool {
        matches!(self, Self::MoveOverlay | Self::InteractiveResize)
    }
}

impl ShellState {
    /// the subsystem currently holding the presentation, if any.
    ///
    /// order is diagnostic only: when several hold at once this names the one
    /// closest to the protocol, which is the most useful to see first.
    pub(in crate::shell) fn presentation_owner(&self) -> Option<PresentationOwner> {
        if self.presentation_transaction_is_active() {
            return Some(PresentationOwner::Transaction);
        }
        if self.resize_transaction_is_queued() {
            return Some(PresentationOwner::QueuedTransaction);
        }
        if self.opening_presentation_is_active() {
            return Some(PresentationOwner::Opening);
        }
        if !self.presentation.outgoing.is_empty() {
            return Some(PresentationOwner::Outgoing);
        }
        if !self.presentation.workspaces.is_empty() {
            return Some(PresentationOwner::WorkspaceTransition);
        }
        if self.presentation.special.is_some() {
            return Some(PresentationOwner::SpecialWorkspace);
        }
        if self.desktop.move_overlay().is_some() {
            return Some(PresentationOwner::MoveOverlay);
        }
        if self.presentation.overview.is_some() {
            return Some(PresentationOwner::Overview);
        }
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            return Some(PresentationOwner::InteractiveResize);
        }
        if self.views.iter().any(|view| view.motion.is_some()) {
            return Some(PresentationOwner::GeometryMotion);
        }
        None
    }

    /// settles every cosmetic transition to its target at once.
    pub(crate) fn settle_visual_presentation(&mut self) -> bool {
        let mut changed = false;
        for owner in PresentationOwner::EVERY {
            changed |= match owner {
                // a round and a grab are not this function's to end.
                PresentationOwner::Transaction
                | PresentationOwner::QueuedTransaction
                | PresentationOwner::MoveOverlay
                | PresentationOwner::InteractiveResize => {
                    debug_assert!(!owner.settles_with_the_desktop());
                    false
                }
                PresentationOwner::Opening => self.settle_window_open_fades(),
                PresentationOwner::Outgoing => self.settle_window_close_fades(),
                PresentationOwner::WorkspaceTransition => {
                    self.settle_numbered_workspace_transitions()
                }
                PresentationOwner::SpecialWorkspace => self.settle_special_workspace_transition(),
                PresentationOwner::Overview => self.settle_overview_transition(),
                // covers both geometry motions and the visual phase owning them.
                PresentationOwner::GeometryMotion => self.settle_window_relayout(),
            };
        }
        changed |= self.settle_border_fades();
        changed |= self.settle_opacity_fades();
        changed
    }

    /// starts whichever workspace transition this round made ready
    pub(in crate::shell) fn handoff_workspace_transitions(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
        timed_out: bool,
    ) -> WorkspaceHandoff {
        if timed_out {
            self.settle_overview_transition();
            self.settle_workspace_transitions();
            return WorkspaceHandoff::None;
        }
        self.handoff_overview_transition();
        let numbered = self.handoff_workspace_switches(source_order, target_order);
        let special = self.handoff_special_workspace_transition(source_order, target_order);
        if numbered {
            WorkspaceHandoff::Numbered
        } else if special {
            WorkspaceHandoff::Special
        } else {
            WorkspaceHandoff::None
        }
    }

    /// hands out the next transition generation
    pub(crate) fn next_generation(&mut self) -> crate::animation::TransitionGeneration {
        let generation = self.presentation.next_transition_generation;
        self.presentation.next_transition_generation =
            self.presentation.next_transition_generation.next();
        generation
    }

    /// settles every group transition the incoming capture does not own
    #[track_caller]
    pub(in crate::shell) fn settle_superseded_transitions(
        &mut self,
        source: CaptureSource,
    ) -> bool {
        let mut changed = false;
        if !matches!(
            source,
            CaptureSource::NumberedWorkspace | CaptureSource::Workspaces
        ) {
            if !self.presentation.workspaces.is_empty() {
                tracing::debug!(
                    ?source,
                    caller = %std::panic::Location::caller(),
                    "workspace switch settled early: a capture superseded it"
                );
            }
            changed |= self.settle_numbered_workspace_transitions();
        }
        if !matches!(
            source,
            CaptureSource::SpecialWorkspace | CaptureSource::Workspaces
        ) {
            changed |= self.settle_special_workspace_transition();
        }
        changed
    }

    /// settles every transition presenting a transformed sample
    pub(crate) fn settle_transformed_presentations(&mut self) -> bool {
        // A preview is direct manipulation of the desktop's projection. A
        // press/grab takes that ownership back before resolving its target.
        if self.workspace_is_driven() {
            return self.settle_visual_presentation();
        }
        let mut changed = false;
        // a resize that took over an opening carries the rest of that
        // transform, so it draws away from its slot for exactly the same
        // reason and settles under exactly the same rule
        let transformed = self
            .views
            .iter()
            .map(crate::shell::view::View::id)
            .filter(|id| self.resize_is_transformed(*id))
            .collect::<Vec<_>>();
        for view in &mut self.views {
            if transformed.contains(&view.id()) {
                view.motion = None;
                changed = true;
            }
            if view
                .open
                .as_ref()
                .is_some_and(super::open::OpeningPresentation::is_transformed)
            {
                view.open = None;
                changed = true;
            }
        }
        if !transformed.is_empty() {
            // its siblings keep animating, so only the batch membership drops -
            // and it has to, or the visual phase holds the transition slot for
            // a member that no longer moves
            self.prune_relayout_batch();
        }
        if self
            .presentation
            .special
            .as_ref()
            .is_some_and(super::special::SpecialWorkspaceTransition::is_transform)
        {
            changed |= self.settle_special_workspace_transition();
        }
        changed
    }
}
