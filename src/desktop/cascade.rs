use super::{DesktopState, ViewId, ViewLifecycle, ViewMode, ViewPresentation};
use crate::layout::LayoutRect;

const OFFSET: i32 = 32;

impl DesktopState {
    pub(crate) fn replace_floating_placement(
        &mut self,
        placement: sweets_config::FloatingPlacement,
    ) {
        self.floating_placement = placement;
    }

    /// resolves automatic placement before a new floating window's first map
    pub(crate) fn place_opening_floating(&mut self, id: ViewId) {
        if self.floating_placement != sweets_config::FloatingPlacement::Cascade {
            return;
        }
        let Some(view) = self.view(id).filter(|view| {
            view.lifecycle == ViewLifecycle::Unmapped
                && view.mode == ViewMode::Floating
                && view.presentation == ViewPresentation::Normal
        }) else {
            return;
        };
        let Some(bounds) = self.bounds_for_view(id) else {
            tracing::debug!(?id, "cascade placement refused: no work area");
            return;
        };
        let workspace = view.workspace;
        let geometry = view
            .floating_geometry
            .unwrap_or_else(|| self.initial_floating_geometry(id, bounds));
        let stack: Vec<_> = self
            .stacking_top_to_bottom()
            .filter(|candidate| {
                *candidate != id
                    && self.workspace_for_view(*candidate) == Some(workspace)
                    && self.is_floating(*candidate)
                    && self.is_visible(*candidate)
                    && !self.is_closing(*candidate)
            })
            .filter_map(|candidate| self.target(candidate))
            .collect();
        let geometry = cascade_geometry(bounds, geometry.size, &stack, OFFSET);
        if let Some(view) = self.views.iter_mut().find(|view| view.id == id) {
            view.floating_geometry = Some(geometry);
        }
        tracing::debug!(?id, ?geometry, "resolved cascade opening placement");
    }
}

fn cascade_geometry(
    bounds: LayoutRect,
    size: (i32, i32),
    stack: &[LayoutRect],
    offset: i32,
) -> LayoutRect {
    let centered = super::floating::centered_geometry(bounds, size);
    let mut candidate = centered;
    let corners: Vec<_> = stack
        .iter()
        .enumerate()
        .filter(|(index, window)| {
            !stack[..*index]
                .iter()
                .any(|above| contains(*above, window.location))
        })
        .map(|(_, window)| window.location)
        .collect();
    // step leaves its corner behind, so no corner can cause a second step
    for _ in 0..corners.len() {
        let Some(corner) = corners.iter().find(|corner| contains(candidate, **corner)) else {
            break;
        };
        let next = LayoutRect::new(
            (
                corner.0.saturating_add(offset.max(1)),
                corner.1.saturating_add(offset.max(1)),
            ),
            centered.size,
        );
        // every accepted step advances both axes; saturation must not turn it into a no-op
        if next.location.0 <= candidate.location.0
            || next.location.1 <= candidate.location.1
            || next.location.0
                > bounds
                    .location
                    .0
                    .saturating_add(bounds.size.0 - next.size.0)
            || next.location.1
                > bounds
                    .location
                    .1
                    .saturating_add(bounds.size.1 - next.size.1)
        {
            return centered;
        }
        candidate = next;
    }
    candidate
}

fn contains(rect: LayoutRect, point: (i32, i32)) -> bool {
    point.0 >= rect.location.0
        && point.1 >= rect.location.1
        && i64::from(point.0) < i64::from(rect.location.0) + i64::from(rect.size.0)
        && i64::from(point.1) < i64::from(rect.location.1) + i64::from(rect.size.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cascade_exposes_corners_and_stays_contained_across_stacks() {
        let bounds = LayoutRect::new((0, 0), (1000, 800));
        let stack = [
            LayoutRect::new((620, 450), (50, 50)),
            LayoutRect::new((550, 360), (20, 20)),
        ];
        assert_eq!(
            cascade_geometry(bounds, (200, 160), &stack, OFFSET).location,
            (652, 482)
        );
        for bounds in [
            LayoutRect::new((0, 0), (1280, 960)),
            LayoutRect::new((-1800, 40), (900, 700)),
            LayoutRect::new((1800, -600), (320, 240)),
            LayoutRect::new((0, 0), (1, 1)),
        ] {
            for size in [(640, 480), (200, 160), (2000, 2000)] {
                let centered = super::super::floating::centered_geometry(bounds, size);
                let mut stack = Vec::new();
                for _ in 0..256 {
                    let result = cascade_geometry(bounds, size, &stack, OFFSET);
                    assert_eq!(
                        super::super::floating::geometry::clamp_contained(result, bounds),
                        result
                    );
                    if stack.len() == 1
                        && centered.location.0 + OFFSET + centered.size.0
                            <= bounds.location.0 + bounds.size.0
                        && centered.location.1 + OFFSET + centered.size.1
                            <= bounds.location.1 + bounds.size.1
                    {
                        assert_eq!(
                            result.location,
                            (centered.location.0 + OFFSET, centered.location.1 + OFFSET)
                        );
                    }
                    stack.insert(0, result);
                }
                let hidden_corner = LayoutRect::new(centered.location, (1, 1));
                assert_eq!(
                    cascade_geometry(bounds, size, &[hidden_corner, centered], OFFSET),
                    cascade_geometry(bounds, size, &[hidden_corner], OFFSET),
                );
                for count in [1, 4, 32, 128] {
                    let stack: Vec<_> = (0..count)
                        .map(|n| {
                            LayoutRect::new(
                                (
                                    bounds.location.0 + n * 97 % 1300 - 200,
                                    bounds.location.1 + n * 53 % 1000 - 160,
                                ),
                                (1 + n * 41 % 700, 1 + n * 71 % 600),
                            )
                        })
                        .collect();
                    let result = cascade_geometry(bounds, size, &stack, OFFSET);
                    assert_eq!(
                        super::super::floating::geometry::clamp_contained(result, bounds),
                        result
                    );
                    if result != centered {
                        for (index, window) in stack.iter().enumerate() {
                            if !stack[..index]
                                .iter()
                                .any(|above| contains(*above, window.location))
                            {
                                assert!(!contains(result, window.location));
                            }
                        }
                    }
                }
            }
        }
    }
}
