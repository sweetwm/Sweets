use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use super::transition::ownership::PresentationOwner;
use crate::desktop::ViewId;

/// Upper bound on retained findings. Windows are already bounded, but the
/// audit must never become the thing that grows without limit
const MAX_FINDINGS: usize = 64;

/// Longest a bounded transition may legitimately hold the presentation
const MAX_HELD_PRESENTATION: Duration = Duration::from_secs(20);

/// One settled managed view as the audit sees it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct AuditSample {
    pub(super) view_id: ViewId,
    pub(super) target_size: (i32, i32),
    pub(super) configured_size: Option<(i32, i32)>,
    pub(super) committed_size: Option<(i32, i32)>,
    pub(super) content_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AuditFinding {
    StaleConfigure,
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

/// True when a client's committed content fills the rectangle in question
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

/// Bounded observation state for the settled-presentation audit
#[derive(Default)]
pub(super) struct PresentationAudit {
    retained: Vec<RetainedFinding>,
    coverage: CoverageProbe,
    /// When the current uninterrupted hold began, if the desktop is held
    held_since: Option<Instant>,
    held_reported: bool,
}

impl PresentationAudit {
    /// Observes one settled sweep and returns the findings worth logging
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
    /// the hold has lasted once it passes the bound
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

    /// Observes one sweep that found the desktop settled
    fn release(&mut self) {
        if self.held_reported {
            debug!("held presentation released");
        }
        self.held_since = None;
        self.held_reported = false;
    }

    /// Drops retained state for a view that no longer exists
    pub(super) fn forget(&mut self, view_id: ViewId) {
        self.retained.retain(|retained| retained.view_id != view_id);
        self.coverage.forget(view_id);
    }
}

/// One drawn view as the transition-coverage probe sees it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DrawnSample {
    pub(super) view_id: ViewId,
    /// Content rectangle this frame is actually drawing the view at.
    pub(super) drawn_size: (i32, i32),
    /// Size the client has actually committed.
    pub(super) committed_size: Option<(i32, i32)>,
}

/// Opt-in observation of the frames the settled audit is blind to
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

    /// True when the transition-coverage probe is switched on for this session
    pub(super) fn drawn_coverage_probe_is_enabled(&self) -> bool {
        CoverageProbe::enabled()
    }

    /// Reports drawn views whose committed content no longer covers the
    /// geometry this frame is drawing them at
    pub(super) fn observe_drawn_coverage(&mut self, samples: &[DrawnSample]) {
        let held = self.presentation_owner();
        let dragged = self.desktop.move_overlay();
        for sample in samples {
            if Some(sample.view_id) == dragged {
                continue;
            }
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
        // A settled, covering view is silent, and so is a covering shrink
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
        // First observation is a candidate, never a report
        assert!(audit.observe(&[stuck]).is_empty());
        // Confirmed by a second observation with no new content
        assert_eq!(audit.observe(&[stuck]).len(), 1);
        // Never repeated while it persists
        assert!(audit.observe(&[stuck]).is_empty());
        // Recovery clears the retained entry, so a later relapse reports again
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
        // New content between observations means the view is in flight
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
