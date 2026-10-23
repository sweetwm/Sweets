use super::{AspectRatio, DesktopState, Direction, ResizeAxis, ResizeEdge, aspect_geometry};
use crate::{desktop::snap::SnapCandidates, layout::LayoutRect};

impl DesktopState {
    pub(crate) fn move_focused_floating_to_edge(&mut self, direction: Direction) -> bool {
        let Some((index, target, _)) = self.focused_floating_target() else {
            tracing::debug!(
                ?direction,
                "floating edge move refused an ineligible window"
            );
            return false;
        };
        let Some(delta) = self.floating_edge_delta(self.views[index].id, target, direction) else {
            tracing::debug!(?direction, "floating edge move has no further edge");
            return false;
        };
        let moved = LayoutRect::new(
            (
                target.location.0.saturating_add(delta.0),
                target.location.1.saturating_add(delta.1),
            ),
            target.size,
        );
        self.commit_floating_geometry(index, target, moved)
    }

    pub(crate) fn grow_focused_floating_to_edge(&mut self, direction: Direction) -> bool {
        let Some((index, target, bounds)) = self.focused_floating_target() else {
            tracing::debug!(
                ?direction,
                "floating edge growth refused an ineligible window"
            );
            return false;
        };
        let id = self.views[index].id;
        let Some(delta) = self.floating_edge_delta(id, target, direction) else {
            tracing::debug!(?direction, "floating edge growth has no further edge");
            return false;
        };
        let edges = ResizeEdge::new(
            direction == Direction::Left,
            direction == Direction::Right,
            direction == Direction::Up,
            direction == Direction::Down,
        );
        let requested = super::resized_geometry(target, edges, delta);
        let requested = self.ratio_edge_growth(id, target, requested, edges, bounds);
        let constrained = self.constrain_floating_geometry(id, requested, edges);
        // A minimum or client aspect hint must not push growth beyond the requested edge.
        let contained =
            crate::desktop::floating::geometry::clamp_contained(constrained, bounds) == constrained;
        let growth = constrained.size.0 >= target.size.0 && constrained.size.1 >= target.size.1;
        let limited =
            constrained.size.0 <= requested.size.0 && constrained.size.1 <= requested.size.1;
        if !contained || !growth || !limited {
            tracing::debug!(
                ?direction,
                "floating edge growth refused incompatible size limits"
            );
            return false;
        }
        let changed = self.commit_floating_geometry(index, target, constrained);
        if !changed {
            tracing::debug!(?direction, "floating edge growth stopped at size limits");
        }
        changed
    }

    fn floating_edge_delta(
        &self,
        id: super::ViewId,
        target: LayoutRect,
        direction: Direction,
    ) -> Option<(i32, i32)> {
        let output = self.output_for_view(id);
        let candidates = self.collect_snap_candidates(id, output, self.snap);
        let gap = if self.snap.respect_gaps() {
            self.snap_inner_gap(output)
        } else {
            0
        };
        next_edge_delta(target, &candidates, direction, gap)
    }

    fn ratio_edge_growth(
        &self,
        id: super::ViewId,
        origin: LayoutRect,
        requested: LayoutRect,
        edges: ResizeEdge,
        bounds: LayoutRect,
    ) -> LayoutRect {
        if !self.keep_aspect_ratio(id) {
            return requested;
        }
        let border = self.border_width(id).saturating_mul(2);
        let Some(ratio) = AspectRatio::from_outer(origin.size, border) else {
            return origin;
        };
        let axis = if edges.left || edges.right {
            ResizeAxis::Horizontal
        } else {
            ResizeAxis::Vertical
        };
        let proposed = aspect_geometry(origin, requested, edges, ratio, axis);
        let mut maximum = proposed.size;
        let capacity = perpendicular_capacity(origin, bounds, axis);
        match axis {
            ResizeAxis::Horizontal => maximum.1 = maximum.1.min(capacity),
            ResizeAxis::Vertical => maximum.0 = maximum.0.min(capacity),
        }
        let limit = self.effective_size_hints(id).constrain((
            maximum.0.saturating_sub(border),
            maximum.1.saturating_sub(border),
        ));
        let limit = (
            limit.0.min(maximum.0.saturating_sub(border)),
            limit.1.min(maximum.1.saturating_sub(border)),
        );
        let (width, height) = ratio.content;
        let size = match axis {
            ResizeAxis::Horizontal => (
                limit
                    .0
                    .min(ratio_limit(limit.1, width, height))
                    .saturating_add(border),
                proposed.size.1,
            ),
            ResizeAxis::Vertical => (
                proposed.size.0,
                limit
                    .1
                    .min(ratio_limit(limit.0, height, width))
                    .saturating_add(border),
            ),
        };
        aspect_geometry(
            origin,
            LayoutRect::new(requested.location, size),
            edges,
            ratio,
            axis,
        )
    }
}

fn ratio_limit(value: i32, numerator: i32, denominator: i32) -> i32 {
    (i64::from(value.max(1)) * i64::from(numerator) / i64::from(denominator))
        .clamp(1, i64::from(i32::MAX)) as i32
}

fn perpendicular_capacity(origin: LayoutRect, bounds: LayoutRect, axis: ResizeAxis) -> i32 {
    let (location, size, bound, extent) = match axis {
        ResizeAxis::Horizontal => (
            origin.location.1,
            origin.size.1,
            bounds.location.1,
            bounds.size.1,
        ),
        ResizeAxis::Vertical => (
            origin.location.0,
            origin.size.0,
            bounds.location.0,
            bounds.size.0,
        ),
    };
    centered_capacity(location, size, bound, extent)
}

fn centered_capacity(location: i32, size: i32, bound: i32, extent: i32) -> i32 {
    let before = location.saturating_sub(bound);
    let after = bound
        .saturating_add(extent)
        .saturating_sub(location.saturating_add(size));
    size.saturating_add(before.min(after).max(0).saturating_mul(2))
}

fn next_edge_delta(
    geometry: LayoutRect,
    candidates: &SnapCandidates,
    direction: Direction,
    gap: i32,
) -> Option<(i32, i32)> {
    let horizontal = matches!(direction, Direction::Left | Direction::Right);
    let positive = matches!(direction, Direction::Right | Direction::Down);
    let interval = |rect: LayoutRect, horizontal: bool| {
        let (start, size) = if horizontal {
            (rect.location.0, rect.size.0)
        } else {
            (rect.location.1, rect.size.1)
        };
        (start, start.saturating_add(size))
    };
    let (near, far) = interval(geometry, horizontal);
    let leading = if positive { far } else { near };
    let across = interval(geometry, !horizontal);
    let (low, high) = interval(candidates.bounds, horizontal);
    let boundary = if positive { high } else { low };
    let sign: i32 = if positive { 1 } else { -1 };
    let next = std::iter::once(boundary)
        .chain(
            candidates
                .windows
                .iter()
                .filter(|window| {
                    let other = interval(**window, !horizontal);
                    across.0 < other.1 && other.0 < across.1
                })
                .flat_map(|window| {
                    let (a, b) = interval(*window, horizontal);
                    [
                        a.saturating_sub(sign.saturating_mul(gap)),
                        b.saturating_sub(sign.saturating_mul(gap)),
                    ]
                }),
        )
        .filter(|edge| {
            *edge >= low
                && *edge <= high
                && if positive {
                    *edge > leading
                } else {
                    *edge < leading
                }
        })
        .min_by_key(|edge| (i64::from(*edge) - i64::from(leading)).abs())?;
    let delta = next.saturating_sub(leading);
    Some(if horizontal { (delta, 0) } else { (0, delta) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_edge_skips_flush_and_nonoverlapping_edges_without_crossing_outputs() {
        let geometry = LayoutRect::new((400, 300), (200, 150));
        let bounds = LayoutRect::new((40, 60), (1000, 700));
        let windows = vec![
            LayoutRect::new((620, 500), (80, 80)),
            LayoutRect::new((600, 300), (100, 150)),
        ];
        let candidates = SnapCandidates::new(bounds, windows);
        assert_eq!(
            next_edge_delta(geometry, &candidates, Direction::Right, 0),
            Some((100, 0))
        );
        assert_eq!(
            next_edge_delta(geometry, &candidates, Direction::Left, 0),
            Some((-360, 0))
        );
        assert_eq!(
            next_edge_delta(geometry, &candidates, Direction::Down, 0),
            Some((0, 310))
        );
        let flush = LayoutRect::new((840, 300), geometry.size);
        assert_eq!(
            next_edge_delta(flush, &candidates, Direction::Right, 0),
            None
        );
        assert_eq!(
            next_edge_delta(geometry, &candidates, Direction::Right, 8),
            Some((92, 0))
        );
    }
}
