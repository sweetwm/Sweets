//! Which window edge a bare pointer press on compositor-owned space resizes

use smithay::utils::{Logical, Point, Rectangle};

use crate::desktop::ResizeEdge;

/// the edge a press at point would resize or None when the point is not
/// on this window's grab area
pub(crate) fn resize_edge_at(
    outer: Rectangle<i32, Logical>,
    content: Rectangle<i32, Logical>,
    grab: u16,
    bounds: Option<Rectangle<i32, Logical>>,
    point: Point<f64, Logical>,
) -> Option<ResizeEdge> {
    if content.size.w <= 0 || content.size.h <= 0 {
        return None;
    }
    let mut area = grow(outer, i32::from(grab));
    if let Some(bounds) = bounds {
        area = area.intersection(bounds)?;
    }
    let area = area.to_f64();
    let content = content.to_f64();
    if !area.contains(point) || content.contains(point) {
        return None;
    }
    let edge = ResizeEdge::new(
        point.x < content.loc.x,
        point.x >= content.loc.x + content.size.w,
        point.y < content.loc.y,
        point.y >= content.loc.y + content.size.h,
    );
    edge.is_valid().then_some(edge)
}

fn grow(rect: Rectangle<i32, Logical>, margin: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (rect.loc.x - margin, rect.loc.y - margin).into(),
        (
            rect.size.w.saturating_add(margin.saturating_mul(2)),
            rect.size.h.saturating_add(margin.saturating_mul(2)),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// a 100x100 window at (100, 100) with a 4px border
    fn window() -> (Rectangle<i32, Logical>, Rectangle<i32, Logical>) {
        (rect(100, 100, 108, 108), rect(104, 104, 100, 100))
    }

    fn edge_at(grab: u16, x: f64, y: f64) -> Option<ResizeEdge> {
        let (outer, content) = window();
        resize_edge_at(outer, content, grab, None, (x, y).into())
    }

    #[test]
    fn content_belongs_to_the_client() {
        assert_eq!(edge_at(8, 150.0, 150.0), None);
        // the first pixel of the content, which is the press the ring may not steal
        assert_eq!(edge_at(8, 104.0, 150.0), None);
        assert_eq!(edge_at(8, 203.9, 150.0), None);
    }

    #[test]
    fn the_ring_resolves_one_side() {
        assert_eq!(
            edge_at(0, 101.0, 150.0),
            Some(ResizeEdge::new(true, false, false, false))
        );
        assert_eq!(
            edge_at(0, 206.0, 150.0),
            Some(ResizeEdge::new(false, true, false, false))
        );
        assert_eq!(
            edge_at(0, 150.0, 101.0),
            Some(ResizeEdge::new(false, false, true, false))
        );
        assert_eq!(
            edge_at(0, 150.0, 206.0),
            Some(ResizeEdge::new(false, false, false, true))
        );
    }

    #[test]
    fn the_corners_resolve_two() {
        assert_eq!(
            edge_at(0, 101.0, 101.0),
            Some(ResizeEdge::new(true, false, true, false))
        );
        assert_eq!(
            edge_at(0, 206.0, 101.0),
            Some(ResizeEdge::new(false, true, true, false))
        );
        assert_eq!(
            edge_at(0, 101.0, 206.0),
            Some(ResizeEdge::new(true, false, false, true))
        );
        assert_eq!(
            edge_at(0, 206.0, 206.0),
            Some(ResizeEdge::new(false, true, false, true))
        );
    }

    #[test]
    fn the_margin_reaches_outside_the_border() {
        // 7px outside the outer edge, which only a margin can claim
        assert_eq!(edge_at(0, 93.0, 150.0), None);
        assert_eq!(
            edge_at(8, 93.0, 150.0),
            Some(ResizeEdge::new(true, false, false, false))
        );
        // and stops where the margin does
        assert_eq!(edge_at(8, 91.0, 150.0), None);
    }

    #[test]
    fn a_zero_margin_on_an_unbordered_window_grabs_nothing() {
        let content = rect(100, 100, 100, 100);
        assert_eq!(
            resize_edge_at(content, content, 0, None, (100.0, 150.0).into()),
            None
        );
    }

    #[test]
    fn the_margin_is_clipped_to_the_output() {
        let (outer, content) = window();
        // an output whose left edge cuts the window's own left margin in half
        let bounds = Some(rect(96, 0, 800, 600));
        assert_eq!(
            resize_edge_at(outer, content, 8, bounds, (97.0, 150.0).into()),
            Some(ResizeEdge::new(true, false, false, false))
        );
        assert_eq!(
            resize_edge_at(outer, content, 8, bounds, (95.0, 150.0).into()),
            None
        );
    }

    #[test]
    fn an_empty_window_resolves_nothing() {
        assert_eq!(
            resize_edge_at(
                rect(10, 10, 0, 0),
                rect(10, 10, 0, 0),
                8,
                None,
                (10.0, 10.0).into()
            ),
            None
        );
    }
}
