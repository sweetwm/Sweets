use crate::desktop::ViewId;

use super::super::view::{CommitEvidence, ConfigureFence, content_covers};

pub(super) struct ConfigureParticipant {
    pub(super) view_id: ViewId,
    pub(super) fence: ConfigureFence,
}

impl ConfigureParticipant {
    pub(super) fn is_ready(&self, evidence: CommitEvidence) -> bool {
        self.fence.is_ready(evidence)
    }
}

/// A coalesced or timed-out round can leave the cached configure equal to the
/// target while the client still presents the previous slot, so
/// `sync_configure` emits nothing and the round would complete with no fence.
/// Resend the cached configure once at that transaction boundary whenever a
/// size-changing or entering participant's committed content cannot cover its
/// target.
pub(super) fn requires_configure_resend(
    entering_presentation: bool,
    size_changed: bool,
    target_size: (i32, i32),
    committed_size: Option<(i32, i32)>,
) -> bool {
    (entering_presentation || size_changed) && !content_covers(target_size, committed_size)
}

/// A superseded round keeps the older held presentation as its source but has
/// already emitted its own configures. When the coalesced round settles back on
/// exactly that presentation, comparing presented against target geometry finds
/// no change and the client is left living on the intermediate configure
/// forever. The last configure a view actually sent is therefore part of the
/// participant decision, not only what the user last saw.
///
/// This applies to displayed views only. An entering view proves readiness
/// through committed coverage instead, and a view entering a hidden workspace
/// receives no frame callbacks, so fencing its stale configure would hold the
/// whole visible round until the bounded timeout.
pub(super) fn configure_is_stale(
    entering_presentation: bool,
    configured_size: Option<(i32, i32)>,
    protocol_target_size: (i32, i32),
) -> bool {
    !entering_presentation && configured_size.is_some_and(|size| size != protocol_target_size)
}

/// A staged transaction may hand off to the renderer only once every
/// participant's commit has been applied. Completing at the pre-commit boundary
/// instead lets another blocker on the same commit - an explicit-sync acquire
/// point, or this transaction's own barrier - hold the client's new buffer past
/// the next render, so the animation destination is built from the previous
/// slot and the whole relayout falls back to instant placement.
pub(super) fn staged_handoff_is_ready(staged: bool, waiting: usize, applying: usize) -> bool {
    staged && waiting == 0 && applying == 0
}

/// True while a staged round has released its participants but at least one of
/// their commits has not been applied.
///
/// Staging signals the barrier and queues every held client for release, so a
/// participant whose commit carries no further blocker is applied in that same
/// turn while one that also carries an explicit-sync acquire point is applied
/// only when its fence signals. Any frame drawn between those two moments is a
/// mixture: the participants that landed own their target buffer while the
/// presentation still holds the source geometry, so one that shrank no longer
/// covers the slot it is drawn in.
pub(super) fn staged_swap_is_incomplete(staged: bool, applying: usize) -> bool {
    staged && applying > 0
}

pub(super) fn pacing_output<'a>(
    presented_output: Option<&'a str>,
    target_output: Option<&'a str>,
) -> Option<&'a str> {
    presented_output.or(target_output)
}

pub(super) fn paces_output(
    waiting: bool,
    presented_output: Option<&str>,
    target_output: Option<&str>,
    output_name: &str,
) -> bool {
    waiting && pacing_output(presented_output, target_output) == Some(output_name)
}

#[cfg(test)]
mod tests {
    use super::{
        configure_is_stale, paces_output, requires_configure_resend, staged_handoff_is_ready,
        staged_swap_is_incomplete,
    };

    #[test]
    fn entering_presentation_requires_covering_content_even_at_the_same_layout_size() {
        assert!(requires_configure_resend(
            true,
            false,
            (1_000, 1_000),
            Some((560, 400))
        ));
        assert!(!requires_configure_resend(
            true,
            false,
            (1_000, 1_000),
            Some((1_000, 1_000))
        ));
    }

    #[test]
    fn a_visible_growth_without_covering_content_is_resent_once() {
        // An idempotent cached configure would otherwise leave this round
        // without a fence and hand a superseded buffer to the renderer.
        assert!(requires_configure_resend(
            false,
            true,
            (1_000, 1_000),
            Some((1_000, 380))
        ));
        // A covered shrink and stable geometry stay idempotent.
        assert!(!requires_configure_resend(
            false,
            true,
            (600, 400),
            Some((1_000, 1_000))
        ));
        assert!(!requires_configure_resend(
            false,
            false,
            (1_000, 1_000),
            Some((1_000, 380))
        ));
    }

    #[test]
    fn a_superseded_configure_keeps_its_displayed_view_in_the_next_round() {
        // The reversal settles on the held presentation, so only the emitted
        // intermediate configure proves the client still owns the wrong size.
        assert!(configure_is_stale(false, Some((918, 1_035)), (918, 2_090)));
        assert!(!configure_is_stale(false, Some((918, 2_090)), (918, 2_090)));
        // A view that has never been configured keeps its existing admission.
        assert!(!configure_is_stale(false, None, (918, 2_090)));
        // An entering view proves readiness through committed coverage, and a
        // hidden destination would never answer a configure fence.
        assert!(!configure_is_stale(true, Some((918, 1_035)), (918, 2_090)));
    }

    #[test]
    fn a_staged_transaction_waits_for_every_applied_commit() {
        // Pending evidence alone must never reach the renderer handoff.
        assert!(!staged_handoff_is_ready(true, 0, 1));
        assert!(!staged_handoff_is_ready(false, 0, 0));
        assert!(!staged_handoff_is_ready(true, 1, 0));
        assert!(staged_handoff_is_ready(true, 0, 0));
    }

    #[test]
    fn a_released_round_is_mid_swap_until_every_commit_lands() {
        // One participant still queued behind its own acquire point while its
        // siblings have already been applied is exactly the mixed frame.
        assert!(staged_swap_is_incomplete(true, 1));
        // Nothing is released before staging, so a waiting round is coherent.
        assert!(!staged_swap_is_incomplete(false, 2));
        // The round hands off in the same turn its last commit lands.
        assert!(!staged_swap_is_incomplete(true, 0));
    }

    #[test]
    fn only_waiting_participants_are_paced_on_their_held_output() {
        // The held presentation wins over the destination: logical ownership
        // may already have moved while the user still looks at the source.
        assert!(paces_output(true, Some("DP-2"), Some("DP-1"), "DP-2"));
        assert!(!paces_output(true, Some("DP-2"), Some("DP-1"), "DP-1"));
        assert!(!paces_output(false, Some("DP-2"), Some("DP-2"), "DP-2"));
    }

    #[test]
    fn an_entering_participant_is_paced_on_the_output_it_enters() {
        // It has no held presentation, and pacing it nowhere left a client
        // that draws only from a frame callback unable to answer its fence.
        assert!(paces_output(true, None, Some("DP-1"), "DP-1"));
        assert!(!paces_output(true, None, Some("DP-1"), "DP-2"));
        // A participant whose round has already forgotten its target paces
        // nothing rather than every output.
        assert!(!paces_output(true, None, None, "DP-1"));
    }
}
