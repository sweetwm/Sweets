//! edge snapping for floating pointer grabs

use sweets_config::SnapConfig;

use crate::layout::LayoutRect;

use super::{OutputId, ViewId};

const RELEASE_FACTOR: i32 = 2;

/// largest number of other floating windows one grab compares against
pub(super) const CANDIDATE_MAX: usize = 16;

/// which of an intervals two edges a grab may move on one axis
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SnapEdges {
    Both,
    Near,
    Far,
    Fixed,
}

/// which edge of the dragged interval a target applies to
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SnapEdge {
    Near,
    Far,
}

/// one coordinate an edge of the dragged rectangle may land on
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SnapTarget {
    position: i32,
    edge: SnapEdge,
    threshold: i32,
}

impl SnapTarget {
    fn offset(self, interval: (i32, i32)) -> i32 {
        let edge = match self.edge {
            SnapEdge::Near => interval.0,
            SnapEdge::Far => interval.1,
        };
        self.position.saturating_sub(edge)
    }

    fn viable(self, interval: (i32, i32), edges: SnapEdges) -> bool {
        match (edges, self.edge) {
            (SnapEdges::Both, _) => true,
            (SnapEdges::Near, SnapEdge::Near) => self.position < interval.1,
            (SnapEdges::Far, SnapEdge::Far) => self.position > interval.0,
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(super) struct SnapCandidates {
    pub(super) bounds: LayoutRect,
    pub(super) windows: Vec<LayoutRect>,
}

impl SnapCandidates {
    pub(super) fn new(bounds: LayoutRect, windows: Vec<LayoutRect>) -> Self {
        Self { bounds, windows }
    }
}

/// captured target on each axis, held across motion events
#[derive(Clone, Default)]
struct SnapLatch {
    horizontal: Option<SnapTarget>,
    vertical: Option<SnapTarget>,
}

#[derive(Clone)]
pub(super) struct FloatingSnap {
    pub(super) view_id: ViewId,
    policy: SnapConfig,
    inner_gap: i32,
    pub(super) output: Option<OutputId>,
    workspace: Option<super::WorkspaceId>,
    candidates: SnapCandidates,
    latch: SnapLatch,
}

impl FloatingSnap {
    pub(super) fn new(
        view_id: ViewId,
        policy: SnapConfig,
        inner_gap: i32,
        output: Option<OutputId>,
        candidates: SnapCandidates,
    ) -> Self {
        Self {
            view_id,
            policy,
            inner_gap: if policy.respect_gaps() { inner_gap } else { 0 },
            output,
            workspace: None,
            candidates,
            latch: SnapLatch::default(),
        }
    }

    pub(super) fn policy(&self) -> SnapConfig {
        self.policy
    }

    /// replaces the candidate set after the grab crossed onto another output
    pub(super) fn rebind(&mut self, output: Option<OutputId>, candidates: SnapCandidates) {
        self.output = output;
        self.candidates = candidates;
        self.latch = SnapLatch::default();
    }

    /// `geometry` with each snapped edge moved onto its captured target
    pub(super) fn apply(
        &mut self,
        geometry: LayoutRect,
        edges: (SnapEdges, SnapEdges),
    ) -> LayoutRect {
        if !self.policy.enabled() {
            return geometry;
        }
        let horizontal = self.resolve(geometry, Axis::Horizontal, edges.0);
        let vertical = self.resolve(geometry, Axis::Vertical, edges.1);
        let (x, width) = apply_axis(geometry.location.0, geometry.size.0, horizontal, edges.0);
        let (y, height) = apply_axis(geometry.location.1, geometry.size.1, vertical, edges.1);
        LayoutRect::new((x, y), (width, height))
    }

    /// how far this axis travels to meet its captured target, zero when none is
    fn resolve(&mut self, geometry: LayoutRect, axis: Axis, edges: SnapEdges) -> i32 {
        let interval = axis.interval(geometry);
        let latch = match axis {
            Axis::Horizontal => &mut self.latch.horizontal,
            Axis::Vertical => &mut self.latch.vertical,
        };
        if edges == SnapEdges::Fixed {
            *latch = None;
            return 0;
        }
        // a captured target holds over a band wider than the one that captured
        // it, so a slow sweep through the boundary cannot chatter
        if let Some(held) = *latch
            && held.viable(interval, edges)
            && held.offset(interval).abs() <= held.threshold.saturating_mul(RELEASE_FACTOR)
        {
            return held.offset(interval);
        }
        let mut best: Option<(i32, SnapTarget)> = None;
        for_each_target(
            &self.candidates,
            geometry,
            axis,
            self.policy,
            self.inner_gap,
            |target| {
                if !target.viable(interval, edges) {
                    return;
                }
                let offset = target.offset(interval);
                if offset.abs() > target.threshold {
                    return;
                }
                if best.is_none_or(|(held, _)| offset.abs() < held.abs()) {
                    best = Some((offset, target));
                }
            },
        );
        match best {
            Some((offset, target)) => {
                *latch = Some(target);
                offset
            }
            None => {
                *latch = None;
                0
            }
        }
    }
}

/// visits every target on `axis`, allocating nothing
fn for_each_target(
    candidates: &SnapCandidates,
    geometry: LayoutRect,
    axis: Axis,
    policy: SnapConfig,
    inner_gap: i32,
    mut visit: impl FnMut(SnapTarget),
) {
    let monitor = i32::from(policy.monitor_gap());
    if monitor > 0 {
        let bounds = axis.interval(candidates.bounds);
        visit(SnapTarget {
            position: bounds.0,
            edge: SnapEdge::Near,
            threshold: monitor,
        });
        visit(SnapTarget {
            position: bounds.1,
            edge: SnapEdge::Far,
            threshold: monitor,
        });
    }
    let window = i32::from(policy.window_gap());
    if window == 0 {
        return;
    }
    let across = axis.other().interval(geometry);
    for other in &candidates.windows {
        let interval = axis.interval(*other);
        // aligning one edge with another is meaningful however the two windows
        // are placed, so it asks nothing of the perpendicular axis
        visit(SnapTarget {
            position: interval.0,
            edge: SnapEdge::Near,
            threshold: window,
        });
        visit(SnapTarget {
            position: interval.1,
            edge: SnapEdge::Far,
            threshold: window,
        });
        // butting against a window only means something while the two actually
        // lie beside each other on the perpendicular axis
        if !overlaps(across, axis.other().interval(*other)) {
            continue;
        }
        visit(SnapTarget {
            position: interval.0.saturating_sub(inner_gap),
            edge: SnapEdge::Far,
            threshold: window,
        });
        visit(SnapTarget {
            position: interval.1.saturating_add(inner_gap),
            edge: SnapEdge::Near,
            threshold: window,
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    /// the rectangle's low and high coordinate on this axis
    fn interval(self, rect: LayoutRect) -> (i32, i32) {
        match self {
            Self::Horizontal => (rect.location.0, rect.location.0.saturating_add(rect.size.0)),
            Self::Vertical => (rect.location.1, rect.location.1.saturating_add(rect.size.1)),
        }
    }
}

fn overlaps(left: (i32, i32), right: (i32, i32)) -> bool {
    left.0 < right.1 && right.0 < left.1
}

fn apply_axis(location: i32, size: i32, offset: i32, edges: SnapEdges) -> (i32, i32) {
    match edges {
        SnapEdges::Both => (location.saturating_add(offset), size),
        SnapEdges::Near => (
            location.saturating_add(offset),
            size.saturating_sub(offset).max(1),
        ),
        SnapEdges::Far => (location, size.saturating_add(offset).max(1)),
        SnapEdges::Fixed => (location, size),
    }
}

impl super::DesktopState {
    /// samples the snap policy and collects this grab's candidate set
    pub(super) fn begin_floating_snap(&mut self, id: ViewId) {
        let policy = self.snap;
        if !policy.enabled() {
            // a session with snapping off pays nothing per grab
            self.floating_snap = None;
            return;
        }
        let output = self.output_for_view(id);
        let candidates = self.collect_snap_candidates(id, output, policy);
        let inner_gap = self.snap_inner_gap(output);
        self.floating_snap = Some(FloatingSnap::new(id, policy, inner_gap, output, candidates));
    }

    pub(crate) fn clear_floating_snap(&mut self) {
        self.floating_snap = None;
    }

    /// `geometry` with the grab's snapped edges moved onto their targets
    pub(super) fn snap_floating_geometry(
        &mut self,
        id: ViewId,
        geometry: LayoutRect,
        edges: (SnapEdges, SnapEdges),
        output: Option<OutputId>,
        workspace: Option<super::WorkspaceId>,
    ) -> LayoutRect {
        if self
            .floating_snap
            .as_ref()
            .is_none_or(|snap| snap.view_id != id || !snap.policy().enabled())
        {
            return geometry;
        }
        if self
            .floating_snap
            .as_ref()
            .is_some_and(|snap| snap.output != output || snap.workspace != workspace)
        {
            let policy = self
                .floating_snap
                .as_ref()
                .map(FloatingSnap::policy)
                .unwrap_or_default();
            let candidates = self.collect_snap_candidates_in(id, output, workspace, policy);
            let gap = workspace.map_or_else(
                || self.snap_inner_gap(output),
                |workspace| self.gaps_for_workspace(workspace.into()).inner(),
            );
            if let Some(snap) = self.floating_snap.as_mut() {
                snap.rebind(output, candidates);
                snap.workspace = workspace;
                snap.inner_gap = if policy.respect_gaps() { gap } else { 0 };
            }
        }
        self.floating_snap
            .as_mut()
            .map_or(geometry, |snap| snap.apply(geometry, edges))
    }

    pub(super) fn collect_snap_candidates(
        &self,
        id: ViewId,
        output: Option<OutputId>,
        policy: SnapConfig,
    ) -> SnapCandidates {
        self.collect_snap_candidates_in(id, output, None, policy)
    }

    fn collect_snap_candidates_in(
        &self,
        id: ViewId,
        output: Option<OutputId>,
        workspace: Option<super::WorkspaceId>,
        policy: SnapConfig,
    ) -> SnapCandidates {
        let bounds = match workspace {
            None => self.snap_bounds(id, output, policy),
            Some(workspace) => {
                let bounds = self.bounds_for_workspace(workspace.into()).or_else(|| {
                    self.outputs
                        .iter()
                        .find(|record| Some(record.id) == output)
                        .map(|record| record.work_area)
                });
                bounds.map(|bounds| {
                    if policy.respect_gaps() {
                        self.gaps_for_workspace(workspace.into())
                            .maximize_bounds(bounds)
                    } else {
                        bounds
                    }
                })
            }
        }
        .unwrap_or(LayoutRect::new((0, 0), (0, 0)));
        let windows = self
            .stacking_top_to_bottom()
            .filter(|other| *other != id)
            .filter(|other| self.is_floating(*other) && self.is_visible(*other))
            .filter(|other| {
                workspace.map_or_else(
                    || self.output_for_view(*other) == output,
                    |workspace| self.workspace_for_view(*other) == Some(workspace.into()),
                )
            })
            .filter_map(|other| self.target(other))
            .take(CANDIDATE_MAX)
            .collect();
        SnapCandidates::new(bounds, windows)
    }

    /// where the dragged window's own edges may land on this output
    fn snap_bounds(
        &self,
        id: ViewId,
        output: Option<OutputId>,
        policy: SnapConfig,
    ) -> Option<LayoutRect> {
        let workspace = self.snap_workspace(id, output)?;
        let bounds = self.bounds_for_workspace(workspace)?;
        if !policy.respect_gaps() {
            return Some(bounds);
        }
        Some(self.gaps_for_workspace(workspace).maximize_bounds(bounds))
    }

    pub(super) fn snap_inner_gap(&self, output: Option<OutputId>) -> i32 {
        self.snap_workspace_for_output(output)
            .map_or(0, |workspace| self.gaps_for_workspace(workspace).inner())
    }

    /// the workspace whose geometry this grab snaps within, which is the one
    /// the grab currently occupies rather than the one the view belongs to
    fn snap_workspace(&self, id: ViewId, output: Option<OutputId>) -> Option<super::WorkspaceRef> {
        self.snap_workspace_for_output(output)
            .or_else(|| self.view(id).map(|view| view.workspace))
    }

    fn snap_workspace_for_output(&self, output: Option<OutputId>) -> Option<super::WorkspaceRef> {
        let output = output?;
        if self.special_output() == Some(output) {
            return self.visible_special_ref();
        }
        self.outputs
            .iter()
            .find(|record| record.id == output)
            .and_then(|record| record.workspace)
            .map(super::WorkspaceRef::from)
    }

    pub(super) fn output_for_view(&self, id: ViewId) -> Option<OutputId> {
        self.view(id)
            .and_then(|view| self.output_id_for_workspace(view.workspace))
    }
}

#[cfg(test)]
mod tests {
    use sweets_config::SnapConfig;

    use super::{FloatingSnap, RELEASE_FACTOR, SnapCandidates, SnapEdges};
    use crate::{desktop::ViewId, layout::LayoutRect};

    const BOUNDS: LayoutRect = LayoutRect {
        location: (0, 0),
        size: (1_000, 800),
    };
    const MOVE: (SnapEdges, SnapEdges) = (SnapEdges::Both, SnapEdges::Both);

    fn policy(monitor_gap: u16, window_gap: u16, respect_gaps: bool) -> SnapConfig {
        SnapConfig::new(true, monitor_gap, window_gap, respect_gaps)
    }

    fn snap(policy: SnapConfig, inner_gap: i32, windows: Vec<LayoutRect>) -> FloatingSnap {
        FloatingSnap::new(
            ViewId::for_test(1),
            policy,
            inner_gap,
            None,
            SnapCandidates::new(BOUNDS, windows),
        )
    }

    fn moved_to(snap: &mut FloatingSnap, x: i32) -> i32 {
        snap.apply(LayoutRect::new((x, 400), (100, 100)), MOVE)
            .location
            .0
    }

    #[test]
    fn a_captured_edge_holds_over_a_wider_band_than_captured_it() {
        let mut snap = snap(policy(10, 0, false), 0, Vec::new());
        // outside the capture distance the pointer is followed exactly
        assert_eq!(moved_to(&mut snap, 25), 25);
        // inside it the near edge lands on the work area
        assert_eq!(moved_to(&mut snap, 7), 0);
        // a captured edge holds out to `RELEASE_FACTOR` times that distance
        assert_eq!(moved_to(&mut snap, 15), 0);
        assert_eq!(moved_to(&mut snap, 10 * RELEASE_FACTOR), 0);
        // and lets go beyond it, without recapturing at the release boundary
        assert_eq!(moved_to(&mut snap, 21), 21);
        assert_eq!(moved_to(&mut snap, 15), 15);
    }

    #[test]
    fn a_slow_sweep_through_the_boundary_never_reverses_the_published_edge() {
        let mut snap = snap(policy(10, 0, false), 0, Vec::new());
        let mut previous = moved_to(&mut snap, 0);
        for raw in 1..=40 {
            let published = moved_to(&mut snap, raw);
            assert!(
                published >= previous,
                "outward sweep reversed at {raw}: {published} after {previous}"
            );
            previous = published;
        }
        for raw in (0..40).rev() {
            let published = moved_to(&mut snap, raw);
            assert!(
                published <= previous,
                "inward sweep reversed at {raw}: {published} after {previous}"
            );
            previous = published;
        }
        assert_eq!(previous, 0);
    }

    #[test]
    fn each_class_captures_only_within_its_own_gap() {
        let neighbour = LayoutRect::new((300, 400), (100, 100));
        // a window gap of zero leaves an adjacent window no pull at all
        let mut windows_off = snap(policy(10, 0, false), 0, vec![neighbour]);
        assert_eq!(moved_to(&mut windows_off, 195), 195);
        assert_eq!(moved_to(&mut windows_off, 6), 0);
        // and a monitor gap of zero leaves the work area none
        let mut monitor_off = snap(policy(0, 10, false), 0, vec![neighbour]);
        assert_eq!(moved_to(&mut monitor_off, 6), 6);
        assert_eq!(moved_to(&mut monitor_off, 195), 200);
    }

    #[test]
    fn respecting_gaps_lands_an_adjacent_edge_a_gap_short_of_flush() {
        let neighbour = LayoutRect::new((300, 400), (100, 100));
        let mut flush = snap(policy(0, 10, false), 8, vec![neighbour]);
        assert_eq!(moved_to(&mut flush, 197), 200);
        // `respect_gaps` reproduces the spacing a tiled slot would have
        let mut spaced = snap(policy(0, 10, true), 8, vec![neighbour]);
        assert_eq!(moved_to(&mut spaced, 197), 192);
    }

    #[test]
    fn butting_against_a_window_needs_a_perpendicular_overlap_but_aligning_does_not() {
        let elsewhere = LayoutRect::new((300, 40), (100, 100));
        let mut snap = snap(policy(0, 10, false), 0, vec![elsewhere]);
        // nothing lies beside the dragged window, so its right edge is free
        assert_eq!(moved_to(&mut snap, 197), 197);
        // its left edge still aligns with the other window's left edge
        assert_eq!(moved_to(&mut snap, 296), 300);
    }

    #[test]
    fn a_resize_moves_only_the_edge_it_drags() {
        let mut snap = snap(policy(10, 0, false), 0, Vec::new());
        let geometry = LayoutRect::new((400, 400), (100, 100));
        // the vertical axis is not being dragged, so it is left alone even
        // though its near edge sits inside the work area's capture distance
        let dragged = snap.apply(
            LayoutRect::new((400, 6), (100, 100)),
            (SnapEdges::Far, SnapEdges::Fixed),
        );
        assert_eq!(dragged.location, (400, 6));
        assert_eq!(dragged.size, (100, 100));
        // growing the high edge onto the work area moves the edge, not the window
        let grown = snap.apply(
            LayoutRect::new((400, 400), (595, 100)),
            (SnapEdges::Far, SnapEdges::Fixed),
        );
        assert_eq!(grown.location, geometry.location);
        assert_eq!(grown.size, (600, 100));
    }

    #[test]
    fn a_resize_never_snaps_its_dragged_edge_past_the_one_it_is_anchored_to() {
        let neighbour = LayoutRect::new((0, 400), (100, 100));
        let mut snap = snap(policy(0, 10, false), 0, vec![neighbour]);
        // the low edge is within reach of the neighbour's high edge, but
        // landing there would invert the rectangle
        let geometry = LayoutRect::new((95, 400), (4, 100));
        let dragged = snap.apply(geometry, (SnapEdges::Near, SnapEdges::Fixed));
        assert_eq!(dragged, geometry);
    }
}
