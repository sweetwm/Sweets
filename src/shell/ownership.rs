//! Who currently owns the presentation.
//!
//! Between two settled desktops something holds what the user sees, and until
//! the consolidation finishes that something can be one of several subsystems.
//! The list below is the whole set. It previously existed only as a twelve
//! clause condition inside the settled-presentation audit, which meant every
//! new owner had to remember to add itself there: forgetting made the audit
//! silently stop observing during that owner's transitions, leaving a detector
//! with a hole in it.
//!
//! This asks a different question from
//! [`super::ShellState::presentation_transaction_is_active`], which is the
//! protocol phase alone. A queued pointer-follow intent waits for that phase
//! and deliberately not for the animation that follows it.

use super::ShellState;
use crate::desktop::ViewId;

/// The family a capture belongs to.
///
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CaptureSource {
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
pub(super) enum WorkspaceHandoff {
    None,
    /// A numbered workspace slid across an output.
    Numbered,
    /// The special workspace overlay appeared or left.
    Special,
}

/// One subsystem holding the presentation between settled states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PresentationOwner {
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
    /// True when a person is holding the presentation through physical input.
    ///
    /// Direct manipulation has no bounded duration by design: the grab lasts
    /// as long as the user drags, so it is never evidence of a stuck desktop.
    pub(super) const fn is_direct_manipulation(self) -> bool {
        matches!(self, Self::MoveOverlay | Self::InteractiveResize)
    }
}

impl ShellState {
    /// The subsystem currently holding the presentation, if any.
    ///
    /// Order is diagnostic only: when several hold at once this names the one
    /// closest to the protocol, which is the most useful to see first.
    pub(super) fn presentation_owner(&self) -> Option<PresentationOwner> {
        if self.presentation_transaction_is_active() {
            return Some(PresentationOwner::Transaction);
        }
        if self.resize_transaction_is_queued() {
            return Some(PresentationOwner::QueuedTransaction);
        }
        if self.opening_presentation_is_active() {
            return Some(PresentationOwner::Opening);
        }
        if !self.outgoing_presentations.is_empty() {
            return Some(PresentationOwner::Outgoing);
        }
        if !self.workspace_transitions.is_empty() {
            return Some(PresentationOwner::WorkspaceTransition);
        }
        if self.special_workspace_transition.is_some() {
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
        // `settle_window_relayout` covers both geometry motions and the visual
        // phase that owns them.
        let mut changed = self.settle_window_relayout();
        changed |= self.settle_window_open_fades();
        changed |= self.settle_window_close_fades();
        changed |= self.settle_workspace_transitions();
        changed
    }

    /// Starts whichever workspace transition this round made ready.
    ///
    /// `timed_out` settles both families instead, because a degraded round
    /// must reach its target rather than animate towards it.
    pub(super) fn handoff_workspace_transitions(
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
    pub(super) fn next_generation(&mut self) -> crate::animation::TransitionGeneration {
        let generation = self.next_transition_generation;
        self.next_transition_generation = self.next_transition_generation.next();
        generation
    }

    /// Settles every group transition the incoming capture does not own.
    ///
    /// This was written out once per capture path, each naming the families it
    /// happened to know about. It is one rule: supersede everything else.
    pub(super) fn settle_superseded_transitions(&mut self, source: CaptureSource) -> bool {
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
        for view in &mut self.views {
            if view
                .open_fade
                .as_ref()
                .is_some_and(super::open_fade::OpeningPresentation::is_transformed)
            {
                view.open_fade = None;
                changed = true;
            }
        }
        if self.special_workspace_transition.as_ref().is_some_and(
            super::special_workspace_transition::SpecialWorkspaceTransition::is_transform,
        ) {
            changed |= self.settle_special_workspace_transition();
        }
        changed
    }
}
