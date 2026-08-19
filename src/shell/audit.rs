//! Self-detection for presentation/protocol divergence.
//!
//! Every silent presentation defect found so far had the same shape: two
//! representations of the current visual state disagreed and nothing noticed.
//! The compositor therefore audits its own settled state and reports a
//! divergence once, with the geometry needed to identify the owner, instead of
//! leaving it to be discovered as a visual artifact.
//!
//! This module observes only. It applies no policy, sends no configure and
//! schedules no redraw, so a finding can never change what the user sees.

use tracing::{debug, info, warn};

use crate::desktop::ViewId;

/// Upper bound on retained findings. Windows are already bounded, but the
/// audit must never become the thing that grows without limit.
const MAX_FINDINGS: usize = 64;

/// One settled managed view as the audit sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AuditSample {
    pub(super) view_id: ViewId,
    /// Size the compositor is presenting for this view.
    pub(super) target_size: (i32, i32),
    /// Size carried by the last configure the view actually sent.
    pub(super) configured_size: Option<(i32, i32)>,
    /// Size the client has actually committed.
    pub(super) committed_size: Option<(i32, i32)>,
    /// Client content generation, used to tell a stuck view from one that is
    /// still catching up.
    pub(super) content_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AuditFinding {
    /// The client was never told the size it is being presented at. This is
    /// always a compositor defect: a settled view that owns a different
    /// configure will keep its old buffer until something else reconfigures it.
    StaleConfigure,
    /// The client was told the right size but its content still cannot fill
    /// the presented slot. The configure path is correct here, so this is a
    /// slow or constrained client rather than a divergence.
    UncoveredContent,
}

impl AuditFinding {
    const fn label(self) -> &'static str {
        match self {
            Self::StaleConfigure => "settled view owns a superseded configure",
            Self::UncoveredContent => "settled client content cannot cover its slot",
        }
    }
}

/// Classifies one settled sample.
///
/// A configure that never reached the client outranks missing coverage,
/// because the missing coverage is then only its symptom.
pub(super) fn classify(sample: AuditSample) -> Option<AuditFinding> {
    if !positive(sample.target_size) {
        return None;
    }
    if sample
        .configured_size
        .is_some_and(|size| size != sample.target_size)
    {
        return Some(AuditFinding::StaleConfigure);
    }
    (!covers(sample.target_size, sample.committed_size)).then_some(AuditFinding::UncoveredContent)
}

const fn positive(size: (i32, i32)) -> bool {
    size.0 > 0 && size.1 > 0
}

fn covers(target: (i32, i32), content: Option<(i32, i32)>) -> bool {
    content.is_some_and(|size| size.0 >= target.0 && size.1 >= target.1)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RetainedFinding {
    view_id: ViewId,
    finding: AuditFinding,
    target_size: (i32, i32),
    content_revision: u64,
    reported: bool,
}

/// Bounded observation state for the settled-presentation audit.
#[derive(Default)]
pub(super) struct PresentationAudit {
    retained: Vec<RetainedFinding>,
}

impl PresentationAudit {
    /// Observes one settled sweep and returns the findings worth logging.
    ///
    /// A divergence is reported only after it survives a second observation
    /// with no new client content in between. An in-flight client therefore
    /// never produces a finding, while a genuinely stuck view is reported
    /// exactly once until it recovers or its target changes.
    pub(super) fn observe(&mut self, samples: &[AuditSample]) -> Vec<(AuditSample, AuditFinding)> {
        let mut reports = Vec::new();
        let mut next = Vec::with_capacity(self.retained.len().min(MAX_FINDINGS));
        for sample in samples {
            let Some(finding) = classify(*sample) else {
                continue;
            };
            let previous = self
                .retained
                .iter()
                .find(|retained| retained.view_id == sample.view_id);
            let confirmed = previous.is_some_and(|retained| {
                retained.finding == finding
                    && retained.target_size == sample.target_size
                    && retained.content_revision == sample.content_revision
            });
            let reported = previous.is_some_and(|retained| retained.reported) && confirmed;
            if confirmed && !reported {
                reports.push((*sample, finding));
            }
            if next.len() < MAX_FINDINGS {
                next.push(RetainedFinding {
                    view_id: sample.view_id,
                    finding,
                    target_size: sample.target_size,
                    content_revision: sample.content_revision,
                    reported: reported || confirmed,
                });
            }
        }
        for retained in &self.retained {
            if retained.reported && !next.iter().any(|entry| entry.view_id == retained.view_id) {
                debug!(
                    view = ?retained.view_id,
                    finding = retained.finding.label(),
                    "settled presentation divergence recovered"
                );
            }
        }
        self.retained = next;
        reports
    }

    /// Drops retained state for a view that no longer exists.
    pub(super) fn forget(&mut self, view_id: ViewId) {
        self.retained.retain(|retained| retained.view_id != view_id);
    }
}

impl super::ShellState {
    /// Audits the settled desktop and reports any confirmed divergence.
    ///
    /// Runs only at the two discrete moments where the presentation is known
    /// to be at rest: after the transaction chain drains, and before the next
    /// capture mutates it. It never runs per frame, per commit or per motion
    /// event.
    pub(super) fn audit_settled_presentation(&mut self) {
        if !self.presentation_is_settled() {
            return;
        }
        let samples = self
            .views
            .iter()
            .filter(|view| {
                let id = view.id();
                self.desktop.is_visible(id) && !self.desktop.is_floating(id)
            })
            .filter_map(|view| {
                Some(AuditSample {
                    view_id: view.id(),
                    target_size: self.desktop.content_target(view.id())?.size,
                    configured_size: view.configured_content_size(),
                    committed_size: view.committed_size(),
                    content_revision: view.content_revision(),
                })
            })
            .collect::<Vec<_>>();
        for (sample, finding) in self.presentation_audit.observe(&samples) {
            report(sample, finding);
        }
    }

    /// True when no transaction, transition or direct manipulation owns the
    /// presentation, so every visible view should already agree with its
    /// protocol state.
    fn presentation_is_settled(&self) -> bool {
        !self.presentation_transaction_is_active()
            && !self.resize_transaction_is_queued()
            && !self.opening_presentation_is_active()
            && self.closing_presentations.is_empty()
            && self.minimize_presentations.is_empty()
            && self.vacated_slot_presentations.is_empty()
            && self.workspace_transitions.is_empty()
            && self.special_workspace_transition.is_none()
            && self.desktop.move_overlay().is_none()
            && self.tiled_resize.is_none()
            && self.floating_resize.is_none()
            && self
                .views
                .iter()
                .all(|view| view.movement.is_none() && view.resize.is_none())
    }

    pub(super) fn forget_audited_view(&mut self, view_id: ViewId) {
        self.presentation_audit.forget(view_id);
    }
}

/// Emits one confirmed finding. `StaleConfigure` is a compositor defect and is
/// warned. Missing coverage behind a correct configure is client behavior, but
/// the user is still looking at unpainted slot area, so it is recorded at info:
/// a finding that only a raised log level can reveal is useless in the session
/// where it actually happens. Both are bounded and reported once.
pub(super) fn report(sample: AuditSample, finding: AuditFinding) {
    match finding {
        AuditFinding::StaleConfigure => warn!(
            view = ?sample.view_id,
            presented = ?sample.target_size,
            configured = ?sample.configured_size,
            committed = ?sample.committed_size,
            "{}",
            finding.label()
        ),
        AuditFinding::UncoveredContent => info!(
            view = ?sample.view_id,
            presented = ?sample.target_size,
            configured = ?sample.configured_size,
            committed = ?sample.committed_size,
            "{}",
            finding.label()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{AuditFinding, AuditSample, PresentationAudit, classify};
    use crate::desktop::ViewId;

    fn sample(
        configured: Option<(i32, i32)>,
        committed: Option<(i32, i32)>,
        revision: u64,
    ) -> AuditSample {
        AuditSample {
            view_id: ViewId::for_test(1),
            target_size: (918, 2_090),
            configured_size: configured,
            committed_size: committed,
            content_revision: revision,
        }
    }

    #[test]
    fn a_superseded_configure_outranks_the_coverage_it_causes() {
        // The exact state a coalesced reversal used to leave behind.
        assert_eq!(
            classify(sample(Some((918, 1_035)), Some((918, 1_035)), 1)),
            Some(AuditFinding::StaleConfigure)
        );
        // Correct configure, client simply has not filled the slot.
        assert_eq!(
            classify(sample(Some((918, 2_090)), Some((918, 1_035)), 1)),
            Some(AuditFinding::UncoveredContent)
        );
        // A settled, covering view is silent, and so is a covering shrink.
        assert_eq!(
            classify(sample(Some((918, 2_090)), Some((918, 2_090)), 1)),
            None
        );
        assert_eq!(
            classify(sample(Some((918, 2_090)), Some((999, 3_000)), 1)),
            None
        );
    }

    #[test]
    fn a_divergence_is_reported_once_and_only_after_client_content_stops_moving() {
        let mut audit = PresentationAudit::default();
        let stuck = sample(Some((918, 1_035)), Some((918, 1_035)), 7);
        // First observation is a candidate, never a report.
        assert!(audit.observe(&[stuck]).is_empty());
        // Confirmed by a second observation with no new content.
        assert_eq!(audit.observe(&[stuck]).len(), 1);
        // Never repeated while it persists.
        assert!(audit.observe(&[stuck]).is_empty());
        // Recovery clears the retained entry, so a later relapse reports again.
        assert!(
            audit
                .observe(&[sample(Some((918, 2_090)), Some((918, 2_090)), 8)])
                .is_empty()
        );
        assert!(audit.observe(&[stuck]).is_empty());
        assert_eq!(audit.observe(&[stuck]).len(), 1);
    }

    #[test]
    fn a_client_that_is_still_committing_is_never_reported() {
        let mut audit = PresentationAudit::default();
        assert!(
            audit
                .observe(&[sample(Some((918, 2_090)), Some((918, 1_035)), 1)])
                .is_empty()
        );
        // New content between observations means the view is in flight.
        assert!(
            audit
                .observe(&[sample(Some((918, 2_090)), Some((918, 1_600)), 2)])
                .is_empty()
        );
        assert!(
            audit
                .observe(&[sample(Some((918, 2_090)), Some((918, 2_090)), 3)])
                .is_empty()
        );
    }
}
