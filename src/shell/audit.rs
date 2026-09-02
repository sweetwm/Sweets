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

use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use super::transition::ownership::PresentationOwner;
use crate::desktop::ViewId;

/// Upper bound on retained findings. Windows are already bounded, but the
/// audit must never become the thing that grows without limit.
const MAX_FINDINGS: usize = 64;

/// Longest a bounded transition may legitimately hold the presentation.
///
/// A protocol round is bounded by its 300 ms deadline and an animation by the
/// 5 s configuration maximum, so a hold beyond this is a defect rather than a
/// slow desktop. Reporting it matters because every other finding in this
/// module observes only settled state: a presentation that never settles makes
/// the whole audit silent, which reads exactly like a healthy desktop.
const MAX_HELD_PRESENTATION: Duration = Duration::from_secs(20);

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

/// True when a client's committed content fills the rectangle in question.
///
/// Shared with retention, which asks the same thing before drawing a view the
/// round has stopped presenting: whatever it retains, it must be able to paint
pub(super) fn covers(target: (i32, i32), content: Option<(i32, i32)>) -> bool {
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
    coverage: CoverageProbe,
    /// When the current uninterrupted hold began, if the desktop is held.
    held_since: Option<Instant>,
    held_reported: bool,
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

    /// Observes one sweep that found the desktop held, and returns how long
    /// the hold has lasted once it passes the bound.
    ///
    /// The clock spans owner changes on purpose: a chain that hands from one
    /// owner to the next without ever settling is exactly the failure worth
    /// reporting. It is reported once per hold, and direct manipulation is
    /// excluded because a pointer grab legitimately lasts as long as the user
    /// drags.
    fn observe_held(&mut self, owner: PresentationOwner, now: Instant) -> Option<Duration> {
        if owner.is_direct_manipulation() {
            self.release();
            return None;
        }
        let since = *self.held_since.get_or_insert(now);
        let held = now.saturating_duration_since(since);
        if held < MAX_HELD_PRESENTATION || self.held_reported {
            return None;
        }
        self.held_reported = true;
        Some(held)
    }

    /// Observes one sweep that found the desktop settled.
    fn release(&mut self) {
        if self.held_reported {
            debug!("held presentation released");
        }
        self.held_since = None;
        self.held_reported = false;
    }

    /// Drops retained state for a view that no longer exists.
    pub(super) fn forget(&mut self, view_id: ViewId) {
        self.retained.retain(|retained| retained.view_id != view_id);
        self.coverage.forget(view_id);
    }
}

/// One drawn view as the transition-coverage probe sees it.
///
/// Only views drawn from their live surface are sampled. A view a transition is
/// drawing from a renderer-owned image has the transition's own geometry, not
/// its client's, so comparing the two would report every shrink animation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DrawnSample {
    pub(super) view_id: ViewId,
    /// Content rectangle this frame is actually drawing the view at.
    pub(super) drawn_size: (i32, i32),
    /// Size the client has actually committed.
    pub(super) committed_size: Option<(i32, i32)>,
}

/// Opt-in observation of the frames the settled audit is blind to.
///
/// The settled sweep runs when the transaction chain drains, so it never sees a
/// frame drawn while a transition owns the presentation - and that is exactly
/// where a commit released early leaves a window drawn inside a slot its new
/// buffer no longer covers. Two such defects survived every automated check in
/// this tree because the mixed frames are one or two frames long and no capture
/// is fast enough to catch them. This probe compares the two sizes on the frame
/// itself, which is per drawn view per frame, so it stays off unless
/// `SWEETS_DEBUG_PRESENTATION_COVERAGE` is `1`.
#[derive(Default)]
struct CoverageProbe {
    reported: Vec<DrawnSample>,
}

impl CoverageProbe {
    fn enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            let enabled = std::env::var_os("SWEETS_DEBUG_PRESENTATION_COVERAGE")
                .and_then(|value| value.into_string().ok())
                .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
            if enabled {
                info!(
                    "presentation coverage probe enabled; every frame is checked and the \
                     result is bounded and reported once per distinct mismatch"
                );
            }
            enabled
        })
    }

    /// Reports each distinct mismatch once, so a transition that spans many
    /// frames produces one line rather than one per frame.
    ///
    /// A mismatch it cannot record is not reported either: this runs per frame,
    /// and a saturated table would otherwise turn into a per-frame log.
    fn observe(&mut self, sample: DrawnSample) -> bool {
        if !positive(sample.drawn_size)
            || covers(sample.drawn_size, sample.committed_size)
            || self.reported.contains(&sample)
            || self.reported.len() >= MAX_FINDINGS
        {
            return false;
        }
        self.reported.push(sample);
        true
    }

    fn forget(&mut self, view_id: ViewId) {
        self.reported.retain(|sample| sample.view_id != view_id);
    }
}

impl super::ShellState {
    /// Audits the settled desktop and reports any confirmed divergence.
    ///
    /// Runs only at the two discrete moments where the presentation may be at
    /// rest: after the transaction chain drains, and before the next capture
    /// mutates it. It never runs per frame, per commit or per motion event.
    ///
    /// A sweep that finds an owner still holding the desktop cannot compare
    /// anything - that is the point of a held presentation - so it observes
    /// how long the hold has lasted instead.
    pub(super) fn audit_settled_presentation(&mut self) {
        if let Some(owner) = self.presentation_owner() {
            if let Some(held) = self.presentation_audit.observe_held(owner, Instant::now()) {
                warn!(
                    ?owner,
                    held_ms = held.as_millis(),
                    "presentation held far longer than any bounded transition"
                );
            }
            return;
        }
        self.presentation_audit.release();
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

    pub(super) fn forget_audited_view(&mut self, view_id: ViewId) {
        self.presentation_audit.forget(view_id);
    }

    /// True when the transition-coverage probe is switched on for this session.
    ///
    /// Checked before the scene collects anything so an ordinary session pays
    /// one boolean per frame.
    pub(super) fn drawn_coverage_probe_is_enabled(&self) -> bool {
        CoverageProbe::enabled()
    }

    /// Reports drawn views whose committed content no longer covers the
    /// geometry this frame is drawing them at.
    pub(super) fn observe_drawn_coverage(&mut self, samples: &[DrawnSample]) {
        let held = self.presentation_owner();
        for sample in samples {
            if self.presentation_audit.coverage.observe(*sample) {
                warn!(
                    view = ?sample.view_id,
                    drawn = ?sample.drawn_size,
                    committed = ?sample.committed_size,
                    owner = ?held,
                    "drawn geometry is not covered by the client's committed content"
                );
            }
        }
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
    use std::time::{Duration, Instant};

    use super::{
        AuditFinding, AuditSample, MAX_HELD_PRESENTATION, PresentationAudit, PresentationOwner,
        classify,
    };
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

    /// A desktop that never settles is the one state every other finding here
    /// is blind to, so the hold is reported once and only after the bound.
    #[test]
    fn a_hold_past_the_bound_reports_once_and_resets_when_released() {
        let mut audit = PresentationAudit::default();
        let start = Instant::now();
        assert!(
            audit
                .observe_held(PresentationOwner::QueuedTransaction, start)
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::QueuedTransaction,
                    start + MAX_HELD_PRESENTATION - Duration::from_millis(1),
                )
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::GeometryMotion,
                    start + MAX_HELD_PRESENTATION,
                )
                .is_some()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::GeometryMotion,
                    start + MAX_HELD_PRESENTATION * 2,
                )
                .is_none()
        );
        audit.release();
        assert!(
            audit
                .observe_held(
                    PresentationOwner::QueuedTransaction,
                    start + MAX_HELD_PRESENTATION * 2,
                )
                .is_none()
        );
    }

    /// A pointer grab has no bounded duration, so it must never be reported.
    #[test]
    fn direct_manipulation_never_reports_a_hold() {
        let mut audit = PresentationAudit::default();
        let start = Instant::now();
        assert!(
            audit
                .observe_held(PresentationOwner::InteractiveResize, start)
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::InteractiveResize,
                    start + MAX_HELD_PRESENTATION * 3,
                )
                .is_none()
        );
    }
}
