//! One complete sample of what the desktop is presenting.
//!
//! Membership, focus, maximized cover, special membership and the special
//! overlay are only meaningful together: an order without its focus, or
//! membership without the overlay that sits above it, describes a desktop that
//! never existed. They were previously five independently nullable fields that
//! every capture, handoff and teardown path had to set and clear in step, and
//! any path that updated some but not all produced exactly the kind of
//! disagreement between two descriptions of the visible state that this
//! codebase has spent a long time chasing.
//!
//! Holding them in one value makes a partial sample unrepresentable.

use super::state::SpecialPresentation;
use crate::desktop::ViewId;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct PresentedScene {
    order: Vec<ViewId>,
    focus: Option<ViewId>,
    maximized: Vec<ViewId>,
    special: Vec<ViewId>,
    special_overlay: Option<SpecialPresentation>,
}

impl PresentedScene {
    pub(super) const fn new(
        order: Vec<ViewId>,
        focus: Option<ViewId>,
        maximized: Vec<ViewId>,
        special: Vec<ViewId>,
        special_overlay: Option<SpecialPresentation>,
    ) -> Self {
        Self {
            order,
            focus,
            maximized,
            special,
            special_overlay,
        }
    }

    pub(super) fn order(&self) -> &[ViewId] {
        &self.order
    }

    pub(super) const fn focus(&self) -> Option<ViewId> {
        self.focus
    }

    pub(super) fn maximized(&self) -> &[ViewId] {
        &self.maximized
    }

    pub(super) fn is_special(&self, view_id: ViewId) -> bool {
        self.special.contains(&view_id)
    }

    pub(super) const fn special_overlay(&self) -> Option<&SpecialPresentation> {
        self.special_overlay.as_ref()
    }

    /// Removes one view from the sample, keeping every part consistent.
    ///
    /// A destroyed view must leave membership, cover and focus together;
    /// forgetting it from one list and not another is what made the sample
    /// disagree with itself.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.order.retain(|candidate| *candidate != view_id);
        self.maximized.retain(|candidate| *candidate != view_id);
        self.special.retain(|candidate| *candidate != view_id);
        if self.focus == Some(view_id) {
            self.focus = replacement_focus;
        }
    }

    #[cfg(test)]
    pub(super) fn with_special_overlay(overlay: SpecialPresentation) -> Self {
        Self {
            special_overlay: Some(overlay),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PresentedScene, SpecialPresentation};
    use crate::desktop::ViewId;
    use crate::layout::LayoutRect;

    #[test]
    fn forgetting_a_view_keeps_every_part_of_the_sample_consistent() {
        let gone = ViewId::for_test(1);
        let survivor = ViewId::for_test(2);
        let mut scene = PresentedScene::new(
            vec![gone, survivor],
            Some(gone),
            vec![gone],
            vec![gone, survivor],
            Some(SpecialPresentation {
                output_name: "DP-1".to_owned(),
                bounds: LayoutRect::new((0, 0), (100, 100)),
            }),
        );
        scene.forget(gone, Some(survivor));
        // Membership, cover and special membership drop together, and focus
        // moves rather than dangling on a view that no longer exists.
        assert_eq!(scene.order(), [survivor]);
        assert_eq!(scene.maximized(), []);
        assert!(!scene.is_special(gone));
        assert!(scene.is_special(survivor));
        assert_eq!(scene.focus(), Some(survivor));
        // The overlay is a property of the sample, not of any one view.
        assert!(scene.special_overlay().is_some());
    }

    #[test]
    fn forgetting_a_view_that_does_not_hold_focus_leaves_focus_alone() {
        let focused = ViewId::for_test(1);
        let gone = ViewId::for_test(2);
        let mut scene = PresentedScene::new(
            vec![focused, gone],
            Some(focused),
            Vec::new(),
            Vec::new(),
            None,
        );
        scene.forget(gone, None);
        assert_eq!(scene.focus(), Some(focused));
    }
}
