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

/// One subsystem holding the presentation between settled states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PresentationOwner {
    /// A held-presentation transaction is fencing its participants.
    Transaction,
    /// A round is coalesced behind the active one.
    QueuedTransaction,
    Opening,
    Closing,
    Minimize,
    VacatedSlot,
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
        if !self.closing_presentations.is_empty() {
            return Some(PresentationOwner::Closing);
        }
        if !self.minimize_presentations.is_empty() {
            return Some(PresentationOwner::Minimize);
        }
        if !self.vacated_slot_presentations.is_empty() {
            return Some(PresentationOwner::VacatedSlot);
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
}
