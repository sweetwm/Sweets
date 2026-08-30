//! Who currently owns the presentation, and how each owner lets go.
//!
//! Between two settled desktops something holds what the user sees. Every
//! member of that set now lives in one [`crate::shell::transaction::Presentation`],
//! but they are still distinguishable, and deliberately so: naming which one
//! holds the desktop is what turns a frozen screen into a one-line diagnosis.
//!
//! The list below is the whole set. It previously existed only as a twelve
//! clause condition inside the settled-presentation audit, which meant every
//! new owner had to remember to add itself there: forgetting made the audit
//! silently stop observing during that owner's transitions, leaving a detector
//! with a hole in it. The two questions asked of the set - who holds it, and
//! how it settles - are now written from the same enumeration, so a new owner
//! fails to compile until both are answered.
//!
//! This asks a different question from
//! [`crate::shell::ShellState::presentation_transaction_is_active`], which is the
//! protocol phase alone. A queued pointer-follow intent waits for that phase
//! and deliberately not for the animation that follows it.

use crate::desktop::ViewId;
use crate::shell::ShellState;

/// The family a capture belongs to.
///
/// A capture opens a new transition, and section 4.4 of the transition design
/// says a new transition supersedes the active one. Everything the incoming
/// capture does not own therefore settles first, so no stale sample is carried
/// into the round about to open. Only the family opening the round keeps its
/// own transition, because that transition is what the round is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum CaptureSource {
    /// An ordinary topology change: layout, resize, open, close or migration.
    Topology,
    NumberedWorkspace,
    SpecialWorkspace,
}

/// Which workspace transition a handoff started, if any.
///
/// The two families were asked separately and answered with a bool each, which
/// left the caller holding two flags that can both be true and a branch to
/// decide what that means. One question with one answer removes the pair: a
/// numbered slide also cancels opening fades, a special overlay does not, and
/// a slide wins when a round somehow started both.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum WorkspaceHandoff {
    None,
    /// A numbered workspace slid across an output.
    Numbered,
    /// The special workspace overlay appeared or left.
    Special,
}

/// One subsystem holding the presentation between settled states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum PresentationOwner {
    /// A held-presentation transaction is fencing its participants.
    Transaction,
    /// A round is coalesced behind the active one.
    QueuedTransaction,
    Opening,
    /// A held image of something that has left the scene: a closing window, a
    /// minimizing window, or a vacated tile cover.
    Outgoing,
    WorkspaceTransition,
    SpecialWorkspace,
    /// An interactive move overlay owns the dragged window.
    MoveOverlay,
    /// A pointer-driven tiled or floating resize owns the layout.
    InteractiveResize,
    /// A view is animating its geometry.
    GeometryMotion,
}

impl PresentationOwner {
    /// Every owner, so the settle path can be driven from the same list the
    /// owner question is answered from.
    const EVERY: [Self; 9] = [
        Self::Transaction,
        Self::QueuedTransaction,
        Self::Opening,
        Self::Outgoing,
        Self::WorkspaceTransition,
        Self::SpecialWorkspace,
        Self::MoveOverlay,
        Self::InteractiveResize,
        Self::GeometryMotion,
    ];

    /// True when this owner lets go because the desktop was told to stop
    /// animating, rather than on its own terms.
    ///
    /// A protocol round completes or reaches its deadline, and a pointer grab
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
            | Self::GeometryMotion => true,
        }
    }

    /// True when a person is holding the presentation through physical input.
    ///
    /// Direct manipulation has no bounded duration by design: the grab lasts
    /// as long as the user drags, so it is never evidence of a stuck desktop.
    pub(in crate::shell) const fn is_direct_manipulation(self) -> bool {
        matches!(self, Self::MoveOverlay | Self::InteractiveResize)
    }
}

impl ShellState {
    /// The subsystem currently holding the presentation, if any.
    ///
    /// Order is diagnostic only: when several hold at once this names the one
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
        if self.tiled_resize.is_some() || self.floating_resize.is_some() {
            return Some(PresentationOwner::InteractiveResize);
        }
        if self.views.iter().any(|view| view.motion.is_some()) {
            return Some(PresentationOwner::GeometryMotion);
        }
        None
    }

    /// Settles every cosmetic transition to its target at once.
    ///
    /// Renderer loss, session deactivation, output topology changes, output
    /// power loss and session lock all need the desktop to stop animating and
    /// show its target immediately. Every one of those call sites used to
    /// enumerate the families by hand, and the lists had already drifted: one
    /// forgot resizes, so a live resize survived an output topology change
    /// that had just invalidated the geometry it was travelling towards.
    ///
    /// The enumeration now exists once, directly below the one that answers
    /// which owner holds the presentation, because they are the same list read
    /// two ways. Adding an owner means adding it to both, in one place.
    ///
    /// `Transaction`, `QueuedTransaction`, `MoveOverlay` and
    /// `InteractiveResize` are deliberately absent: a protocol round must
    /// complete or reach its own deadline, and a pointer grab belongs to the
    /// user rather than to a renderer failure.
    pub(crate) fn settle_visual_presentation(&mut self) -> bool {
        let mut changed = false;
        for owner in PresentationOwner::EVERY {
            changed |= match owner {
                // A round and a grab are not this function's to end.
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
                // Covers both geometry motions and the visual phase owning them.
                PresentationOwner::GeometryMotion => self.settle_window_relayout(),
            };
        }
        changed
    }

    /// Starts whichever workspace transition this round made ready.
    ///
    /// `timed_out` settles both families instead, because a degraded round
    /// must reach its target rather than animate towards it.
    pub(in crate::shell) fn handoff_workspace_transitions(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
        timed_out: bool,
    ) -> WorkspaceHandoff {
        if timed_out {
            self.settle_workspace_transitions();
            return WorkspaceHandoff::None;
        }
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

    /// Hands out the next transition generation.
    ///
    /// One sequence for the whole desktop, not one per family. A generation is
    /// how a sample proves which transition produced it, and four independent
    /// sequences meant that proof only held inside the family that issued it:
    /// two families could hold the same number at the same moment, and nothing
    /// could ask whether a sample belonged to the current transition without
    /// first knowing whose it was. The renderer's snapshot key already carried
    /// the view and the role, so this makes an existing key unambiguous rather
    /// than changing what it distinguishes.
    pub(in crate::shell) fn next_generation(&mut self) -> crate::animation::TransitionGeneration {
        let generation = self.presentation.next_transition_generation;
        self.presentation.next_transition_generation =
            self.presentation.next_transition_generation.next();
        generation
    }

    /// Settles every group transition the incoming capture does not own.
    ///
    /// This was written out once per capture path, each naming the families it
    /// happened to know about. It is one rule: supersede everything else.
    pub(in crate::shell) fn settle_superseded_transitions(
        &mut self,
        source: CaptureSource,
    ) -> bool {
        let mut changed = false;
        if source != CaptureSource::NumberedWorkspace {
            changed |= self.settle_numbered_workspace_transitions();
        }
        if source != CaptureSource::SpecialWorkspace {
            changed |= self.settle_special_workspace_transition();
        }
        changed
    }

    /// Settles every transition presenting a transformed sample.
    ///
    /// Hit testing cannot invert a scale or a slide, so a window drawn away
    /// from its layout rectangle cannot be clicked where it appears. Rather
    /// than route a button through a transform, the first genuine press
    /// settles those transitions and lets the click land on the settled
    /// desktop. A fade needs no such rule: it never moves what it draws, and
    /// neither does a numbered workspace slide, whose hit testing already
    /// reads the accepted geometry rather than the sample on screen.
    ///
    /// This was one rule written once per family, called in pairs at both of
    /// its call sites. It is a question about a property of the presentation,
    /// not about which family owns it.
    pub(crate) fn settle_transformed_presentations(&mut self) -> bool {
        let mut changed = false;
        // A resize that took over an opening carries the rest of that
        // transform, so it draws away from its slot for exactly the same
        // reason and settles under exactly the same rule.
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
            // Its siblings keep animating, so only the batch membership drops -
            // and it has to, or the visual phase holds the transition slot for
            // a member that no longer moves.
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
