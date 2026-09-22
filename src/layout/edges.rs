use super::LayoutRect;

/// logical-pixel lengths removed from each side of a rectangle
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayoutEdges {
    top: i32,
    bottom: i32,
    left: i32,
    right: i32,
}

impl LayoutEdges {
    /// bound on one resolved edge, matching `sweets_config::Edges::MAX`
    const MAX: i32 = 4_096;

    pub(crate) fn new(top: i32, bottom: i32, left: i32, right: i32) -> Self {
        let bound = |length: i32| length.clamp(0, Self::MAX);
        Self {
            top: bound(top),
            bottom: bound(bottom),
            left: bound(left),
            right: bound(right),
        }
    }

    /// the same length on all four edges
    #[cfg(test)]
    pub(crate) fn uniform(length: i32) -> Self {
        Self::new(length, length, length, length)
    }

    pub(crate) fn from_config(edges: sweets_config::Edges) -> Self {
        Self::new(
            i32::from(edges.top()),
            i32::from(edges.bottom()),
            i32::from(edges.left()),
            i32::from(edges.right()),
        )
    }

    pub(crate) fn offset(self, amount: i32) -> Self {
        Self::new(
            self.top.saturating_add(amount),
            self.bottom.saturating_add(amount),
            self.left.saturating_add(amount),
            self.right.saturating_add(amount),
        )
    }

    /// whether both axes can hold this inset with a pixel left over
    pub(crate) fn fits(self, bounds: LayoutRect) -> bool {
        self.left.saturating_add(self.right) < bounds.size.0.max(0)
            && self.top.saturating_add(self.bottom) < bounds.size.1.max(0)
    }

    /// removes each edge from `bounds`, keeping both axes at least one pixel wide
    pub(crate) fn inset(self, bounds: LayoutRect) -> LayoutRect {
        let width = bounds.size.0.max(0);
        let height = bounds.size.1.max(0);
        let (left, right) = bounded_pair(self.left, self.right, width);
        let (top, bottom) = bounded_pair(self.top, self.bottom, height);
        LayoutRect::new(
            (
                bounds.location.0.saturating_add(left),
                bounds.location.1.saturating_add(top),
            ),
            (
                width.saturating_sub(left).saturating_sub(right),
                height.saturating_sub(top).saturating_sub(bottom),
            ),
        )
    }
}

/// reduces one axis' pair of edges so the remainder keeps at least one pixel
fn bounded_pair(near: i32, far: i32, span: i32) -> (i32, i32) {
    let total = near.saturating_add(far);
    let room = span.saturating_sub(1).max(0);
    if total <= room {
        return (near, far);
    }
    if total == 0 {
        return (0, 0);
    }
    let near = i32::try_from(i64::from(near) * i64::from(room) / i64::from(total)).unwrap_or(0);
    (near, room.saturating_sub(near))
}

#[cfg(test)]
mod tests {
    use super::{LayoutEdges, LayoutRect};

    #[test]
    fn an_oversized_inset_is_reduced_in_proportion_and_keeps_one_pixel() {
        let bounds = LayoutRect::new((0, 0), (100, 40));
        let inset = LayoutEdges::new(0, 0, 300, 100).inset(bounds);
        assert_eq!(inset.size, (1, 40));
        assert_eq!(inset.location, (74, 0));
        assert!(!LayoutEdges::new(0, 0, 300, 100).fits(bounds));

        let both = LayoutEdges::uniform(4_096).inset(bounds);
        assert_eq!(both.size, (1, 1));

        let edges = LayoutEdges::new(10, 29, 20, 79);
        assert!(edges.fits(bounds));
        let exact = edges.inset(bounds);
        assert_eq!(exact.size, (1, 1));
        assert_eq!(exact.location, (20, 10));
    }
}
