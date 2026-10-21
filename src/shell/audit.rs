use std::time::{Duration, Instant};

use tracing::{debug, info, warn};

use super::transition::ownership::PresentationOwner;
use crate::desktop::ViewId;

/// upper bound on retained findings. Windows are already bounded, but the
/// audit must never become the thing that grows without limit
const MAX_FINDINGS: usize = 64;

/// longest a bounded transition may legitimately hold the presentation
const MAX_HELD_PRESENTATION: Duration = Duration::from_secs(20);

/// which of the two settled-sweep sites is observing
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SweepKind {
    Capture,
    Drain,
}

/// what a hold past the bound reports about itself
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct HeldReport {
    pub(super) held: Duration,
    pub(super) sweeps: u32,
    pub(super) captures: u32,
}

/// one settled managed view as the audit sees it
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

/// true when a client's committed content fills the rectangle in question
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

/// bounded observation state for the settled-presentation audit
#[derive(Default)]
pub(super) struct PresentationAudit {
    retained: Vec<RetainedFinding>,
    coverage: CoverageProbe,
    /// when the current uninterrupted hold began, if the desktop is held
    held_since: Option<Instant>,
    held_reported: bool,
    held_sweeps: u32,
    held_captures: u32,
}

impl PresentationAudit {
    /// observes one settled sweep and returns the findings worth logging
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

    /// observes one sweep that found the desktop held, and describes the hold
    /// once it passes the bound
    fn observe_held(
        &mut self,
        owner: PresentationOwner,
        now: Instant,
        kind: SweepKind,
    ) -> Option<HeldReport> {
        if owner.is_direct_manipulation() {
            self.release();
            return None;
        }
        let since = *self.held_since.get_or_insert(now);
        self.held_sweeps = self.held_sweeps.saturating_add(1);
        if kind == SweepKind::Capture {
            self.held_captures = self.held_captures.saturating_add(1);
        }
        let held = now.saturating_duration_since(since);
        if held < MAX_HELD_PRESENTATION || self.held_reported {
            return None;
        }
        self.held_reported = true;
        Some(HeldReport {
            held,
            sweeps: self.held_sweeps,
            captures: self.held_captures,
        })
    }

    /// observes one sweep that found the desktop settled
    fn release(&mut self) {
        if self.held_reported {
            debug!("held presentation released");
        }
        self.held_since = None;
        self.held_reported = false;
        self.held_sweeps = 0;
        self.held_captures = 0;
    }

    /// drops retained state for a view that no longer exists
    pub(super) fn forget(&mut self, view_id: ViewId) {
        self.retained.retain(|retained| retained.view_id != view_id);
        self.coverage.forget(view_id);
    }
}

/// one drawn view as the transition-coverage probe sees it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DrawnSample {
    pub(super) view_id: ViewId,
    pub(super) drawn_size: (i32, i32),
    pub(super) committed_size: Option<(i32, i32)>,
}

/// opt-in observation of the frames the settled audit is blind to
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

    /// reports each distinct mismatch once, so a transition that spans many
    /// frames produces one line rather than one per frame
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
    /// audits the settled desktop and reports any confirmed divergence
    pub(super) fn audit_settled_presentation(&mut self, kind: SweepKind) {
        if let Some(owner) = self.presentation_owner() {
            if (owner == PresentationOwner::WorkspaceTransition && self.workspace_is_driven())
                || (owner == PresentationOwner::Overview && self.overview_is_driven())
            {
                self.presentation_audit.release();
                return;
            }
            if let Some(report) = self
                .presentation_audit
                .observe_held(owner, Instant::now(), kind)
            {
                warn!(
                    ?owner,
                    held_ms = report.held.as_millis(),
                    sweeps = report.sweeps,
                    captures = report.captures,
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
                self.view_is_drawn(id, false) && !self.desktop.is_floating(id)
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

    /// true when the transition-coverage probe is switched on for this session
    pub(super) fn drawn_coverage_probe_is_enabled(&self) -> bool {
        CoverageProbe::enabled()
    }

    /// reports drawn views whose committed content no longer covers the
    /// geometry this frame is drawing them at
    pub(super) fn observe_drawn_coverage(&mut self, samples: &[DrawnSample]) {
        let held = self.presentation_owner();
        let dragged = self.desktop.move_overlay();
        for sample in samples {
            if Some(sample.view_id) == dragged {
                continue;
            }
            if self.presentation_audit.coverage.observe(*sample) {
                let context = self.coverage_context(sample.view_id);
                warn!(
                    view = ?sample.view_id,
                    drawn = ?sample.drawn_size,
                    committed = ?sample.committed_size,
                    owner = ?held,
                    round = ?context.round,
                    role = context.role,
                    fence = ?context.fence,
                    applied = ?context.applied,
                    interactive_resize = context.interactive_resize,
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
        SweepKind, classify,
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
        assert_eq!(
            classify(sample(Some((918, 1_035)), Some((918, 1_035)), 1)),
            Some(AuditFinding::StaleConfigure)
        );
        // correct configure, client simply has not filled the slot
        assert_eq!(
            classify(sample(Some((918, 2_090)), Some((918, 1_035)), 1)),
            Some(AuditFinding::UncoveredContent)
        );
        // a settled, covering view is silent, and so is a covering shrink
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
        // first observation is a candidate, never a report
        assert!(audit.observe(&[stuck]).is_empty());
        // confirmed by a second observation with no new content
        assert_eq!(audit.observe(&[stuck]).len(), 1);
        // never repeated while it persists
        assert!(audit.observe(&[stuck]).is_empty());
        // recovery clears the retained entry, so a later relapse reports again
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
        // new content between observations means the view is in flight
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

    #[test]
    fn a_hold_past_the_bound_reports_once_and_resets_when_released() {
        let mut audit = PresentationAudit::default();
        let start = Instant::now();
        assert!(
            audit
                .observe_held(
                    PresentationOwner::QueuedTransaction,
                    start,
                    SweepKind::Drain
                )
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::QueuedTransaction,
                    start + MAX_HELD_PRESENTATION - Duration::from_millis(1),
                    SweepKind::Drain,
                )
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::GeometryMotion,
                    start + MAX_HELD_PRESENTATION,
                    SweepKind::Drain,
                )
                .is_some()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::GeometryMotion,
                    start + MAX_HELD_PRESENTATION * 2,
                    SweepKind::Drain,
                )
                .is_none()
        );
        audit.release();
        assert!(
            audit
                .observe_held(
                    PresentationOwner::QueuedTransaction,
                    start + MAX_HELD_PRESENTATION * 2,
                    SweepKind::Drain,
                )
                .is_none()
        );
    }

    #[test]
    fn a_held_report_separates_sustained_input_from_a_stuck_owner() {
        let mut sustained = PresentationAudit::default();
        let start = Instant::now();
        let mut report = None;
        for step in 0..=40 {
            report = sustained.observe_held(
                PresentationOwner::GeometryMotion,
                start + MAX_HELD_PRESENTATION * step / 40,
                // every action captures before installing its round
                SweepKind::Capture,
            );
        }
        let sustained = report.expect("the bound was passed");
        assert_eq!(sustained.sweeps, 41);
        assert_eq!(sustained.captures, 41);

        let mut stuck = PresentationAudit::default();
        assert!(
            stuck
                .observe_held(PresentationOwner::GeometryMotion, start, SweepKind::Drain)
                .is_none()
        );
        let stuck = stuck
            .observe_held(
                PresentationOwner::GeometryMotion,
                start + MAX_HELD_PRESENTATION,
                SweepKind::Drain,
            )
            .expect("the bound was passed");
        assert_eq!(stuck.held, sustained.held);
        assert_eq!(stuck.sweeps, 2);
        assert_eq!(stuck.captures, 0);
    }

    #[test]
    fn releasing_resets_the_hold_counters() {
        let mut audit = PresentationAudit::default();
        let start = Instant::now();
        for step in 0..3 {
            audit.observe_held(
                PresentationOwner::Outgoing,
                start + Duration::from_millis(step),
                SweepKind::Capture,
            );
        }
        audit.release();
        assert!(
            audit
                .observe_held(PresentationOwner::Outgoing, start, SweepKind::Drain)
                .is_none()
        );
        let report = audit
            .observe_held(
                PresentationOwner::Outgoing,
                start + MAX_HELD_PRESENTATION,
                SweepKind::Drain,
            )
            .expect("the bound was passed");
        assert_eq!(report.sweeps, 2);
        assert_eq!(report.captures, 0);
    }

    #[test]
    fn direct_manipulation_never_reports_a_hold() {
        let mut audit = PresentationAudit::default();
        let start = Instant::now();
        assert!(
            audit
                .observe_held(
                    PresentationOwner::InteractiveResize,
                    start,
                    SweepKind::Drain
                )
                .is_none()
        );
        assert!(
            audit
                .observe_held(
                    PresentationOwner::InteractiveResize,
                    start + MAX_HELD_PRESENTATION * 3,
                    SweepKind::Drain,
                )
                .is_none()
        );
    }
}
