//! One complete sample of what the desktop is presenting.
//!
//! The sample has two halves that were previously stored apart. The global
//! half - membership, focus, the covering window, special membership and the
//! special overlay - lived as five independently nullable fields on
//! `Presentation`. The per-view half - outer and content geometry,
//! visual output, output exclusivity and appearance - lived on each `View`.
//! Nothing tied them together, so every capture, handoff and teardown path had
//! to keep two descriptions of the visible desktop in step by hand, and any
//! path that updated one and not the other produced exactly the disagreement
//! this codebase has spent a long time chasing.
//!
//! Both halves now live here. A partial global sample is unrepresentable, and
//! per-view geometry is reached through the same value that describes
//! membership.
//!
//! One asymmetry is deliberate and is now stated by the type rather than
//! implied by a loop somewhere else: releasing the held sample keeps the
//! per-view entry of any view the caller marks as retained. Minimized views use
//! that to keep a restore source after the chain goes idle.

use std::collections::HashMap;

use super::state::SpecialPresentation;
use crate::desktop::ViewId;
use crate::layout::LayoutRect;
use crate::shell::appearance::PresentedAppearance;

/// How a view was covering its workspace in the presented sample.
///
/// The sample carried an untyped list of maximized views, which could not
/// answer whether a covering window was maximized or fullscreen. That
/// distinction decides whether a round may animate the window's geometry: a
/// fullscreen state change is the protocol signal by which a client recomposes
/// its content, and a resize interpolates between two frames of one picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum CoverKind {
    Maximized,
    Fullscreen,
    /// One view its layout presents alone, its siblings mapped behind it.
    ///
    /// Distinct from `Maximized` because nothing about the view's own state
    /// says it covers - its workspace's layout does - so it stops covering the
    /// moment the layout changes or another view is promoted over it.
    Layout,
}

/// One covering view and the kind of cover it held.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct PresentedCover {
    pub(in crate::shell) view: ViewId,
    pub(in crate::shell) kind: CoverKind,
}

impl PresentedCover {
    /// The views in `covers` holding `kind`.
    pub(in crate::shell) fn views_of(covers: &[Self], kind: CoverKind) -> Vec<ViewId> {
        covers
            .iter()
            .filter(|cover| cover.kind == kind)
            .map(|cover| cover.view)
            .collect()
    }
}

/// One view's presented geometry and appearance.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PresentedView {
    outer: LayoutRect,
    content: LayoutRect,
    output_name: String,
    output_exclusive: bool,
    appearance: PresentedAppearance,
    /// The rectangle the renderer last drew this view at, when that is not the
    /// sample above.
    ///
    /// The sample is the view's slot, which is what a later round animates. A
    /// transformed resize draws the window away from that slot, and its own
    /// transition is the only thing that knows where - so retiring it without
    /// recording this leaves anything freezing the presentation afterwards, a
    /// close above all, holding the slot and clipping the image it is drawn
    /// from. Stored absolute rather than as a transform because the slot it
    /// was relative to may be gone by then too.
    drawn: Option<crate::shell::transition::resize::ResizeGeometry>,
}

impl PresentedView {
    pub(super) const fn target(&self) -> (LayoutRect, LayoutRect) {
        (self.outer, self.content)
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(super) const fn drawn(&self) -> Option<crate::shell::transition::resize::ResizeGeometry> {
        self.drawn
    }

    pub(super) const fn output_exclusive(&self) -> bool {
        self.output_exclusive
    }

    pub(super) const fn appearance(&self) -> PresentedAppearance {
        self.appearance
    }
}

/// The membership a transition is moving toward.
///
/// Maximized cover and per-view appearance are deliberately absent. Both are
/// resolved at handoff rather than at admission, because a live appearance
/// reload during the round must reach the target; freezing them here would
/// silently pin the desktop to the styling that existed when the round opened.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct TargetMembership {
    order: Vec<ViewId>,
    focus: Option<ViewId>,
    special: Vec<ViewId>,
    special_overlay: Option<SpecialPresentation>,
}

impl TargetMembership {
    pub(super) const fn new(
        order: Vec<ViewId>,
        focus: Option<ViewId>,
        special: Vec<ViewId>,
        special_overlay: Option<SpecialPresentation>,
    ) -> Self {
        Self {
            order,
            focus,
            special,
            special_overlay,
        }
    }

    pub(super) fn order(&self) -> &[ViewId] {
        &self.order
    }

    /// Consumes the membership at handoff, where the caller supplies the
    /// maximized cover it resolves from live state.
    pub(super) fn into_hold_parts(
        self,
    ) -> (
        Vec<ViewId>,
        Option<ViewId>,
        Vec<ViewId>,
        Option<SpecialPresentation>,
    ) {
        (self.order, self.focus, self.special, self.special_overlay)
    }

    /// Removes a destroyed view from every part of the target together, for
    /// the same reason [`PresentedScene::forget`] exists.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.order.retain(|candidate| *candidate != view_id);
        self.special.retain(|candidate| *candidate != view_id);
        if self.focus == Some(view_id) {
            self.focus = replacement_focus;
        }
    }
}

/// The global half of the sample, present only while a chain holds the desktop.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct HeldSample {
    order: Vec<ViewId>,
    focus: Option<ViewId>,
    covers: Vec<PresentedCover>,
    special: Vec<ViewId>,
    special_overlay: Option<SpecialPresentation>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PresentedScene {
    held: Option<HeldSample>,
    views: HashMap<ViewId, PresentedView>,
}

impl PresentedScene {
    /// Installs the global half. The per-view half is written separately as
    /// each view's geometry is captured or handed off.
    pub(super) fn hold(
        &mut self,
        order: Vec<ViewId>,
        focus: Option<ViewId>,
        covers: Vec<PresentedCover>,
        special: Vec<ViewId>,
        special_overlay: Option<SpecialPresentation>,
    ) {
        self.held = Some(HeldSample {
            order,
            focus,
            covers,
            special,
            special_overlay,
        });
    }

    #[cfg(test)]
    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub(super) fn order(&self) -> Option<&[ViewId]> {
        self.held.as_ref().map(|held| held.order.as_slice())
    }

    /// `None` when nothing is held, `Some(focus)` for the held focus.
    pub(super) fn focus(&self) -> Option<Option<ViewId>> {
        self.held.as_ref().map(|held| held.focus)
    }

    pub(super) fn covers(&self) -> Option<&[PresentedCover]> {
        self.held.as_ref().map(|held| held.covers.as_slice())
    }

    /// `None` when nothing is held, so the caller can fall back to live state.
    pub(super) fn is_special(&self, view_id: ViewId) -> Option<bool> {
        self.held
            .as_ref()
            .map(|held| held.special.contains(&view_id))
    }

    /// `None` when nothing is held; the inner option is the held overlay.
    pub(super) fn special_overlay(&self) -> Option<Option<&SpecialPresentation>> {
        self.held.as_ref().map(|held| held.special_overlay.as_ref())
    }

    pub(super) fn view(&self, view_id: ViewId) -> Option<&PresentedView> {
        self.views.get(&view_id)
    }

    pub(super) fn set_view(
        &mut self,
        view_id: ViewId,
        outer: LayoutRect,
        content: LayoutRect,
        output_name: String,
        output_exclusive: bool,
        appearance: PresentedAppearance,
    ) {
        self.views.insert(
            view_id,
            PresentedView {
                outer,
                content,
                output_name,
                output_exclusive,
                appearance,
                drawn: None,
            },
        );
    }

    /// Records where a transformed transition last drew this view.
    ///
    /// Separate from [`Self::set_view`], which clears it: every other caller
    /// holds a settled sample, and only a live transition has anything to
    /// leave behind.
    pub(super) fn set_view_drawn(
        &mut self,
        view_id: ViewId,
        drawn: Option<crate::shell::transition::resize::ResizeGeometry>,
    ) {
        if let Some(view) = self.views.get_mut(&view_id) {
            view.drawn = drawn;
        }
    }

    /// Applies a live appearance decision to a view that is already held.
    ///
    /// A reload restyles held windows at their source geometry without
    /// restarting the transaction, so this touches appearance and nothing else.
    pub(super) fn replace_appearance_decision(
        &mut self,
        view_id: ViewId,
        decision: crate::shell::appearance::AppearanceDecision,
        opacity: sweets_config::ViewOpacity,
        dim: sweets_config::ViewDim,
    ) {
        if let Some(view) = self.views.get_mut(&view_id) {
            view.appearance.replace_decision(decision, opacity, dim);
        }
    }

    pub(super) fn replace_appearance_blur(
        &mut self,
        view_id: ViewId,
        blur: sweets_config::BlurConfig,
        blur_epoch: u64,
    ) {
        if let Some(view) = self.views.get_mut(&view_id) {
            view.appearance.replace_blur(blur, blur_epoch);
        }
    }

    pub(super) fn replace_appearance_shadow(
        &mut self,
        view_id: ViewId,
        shadow: Option<sweets_config::ShadowConfig>,
    ) {
        if let Some(view) = self.views.get_mut(&view_id) {
            view.appearance.replace_shadow(shadow);
        }
    }

    /// Removes one view from the sample, keeping every part consistent.
    ///
    /// A destroyed view must leave membership, cover, special membership,
    /// focus and its own geometry together; forgetting it from one place and
    /// not another is what made the sample disagree with itself.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.views.remove(&view_id);
        let Some(held) = self.held.as_mut() else {
            return;
        };
        held.order.retain(|candidate| *candidate != view_id);
        held.covers.retain(|cover| cover.view != view_id);
        held.special.retain(|candidate| *candidate != view_id);
        if held.focus == Some(view_id) {
            held.focus = replacement_focus;
        }
    }

    /// Drops the held sample and every per-view entry the caller does not
    /// retain. A retained view keeps its geometry as a later restore source.
    pub(super) fn release_held(&mut self, retain: impl Fn(ViewId) -> bool) {
        self.held = None;
        self.views.retain(|view_id, _| retain(*view_id));
    }
}

#[cfg(test)]
mod tests {
    use super::{CoverKind, PresentedCover, PresentedScene, SpecialPresentation};
    use crate::desktop::ViewId;
    use crate::layout::LayoutRect;
    use crate::shell::appearance::PresentedAppearance;

    fn rect() -> LayoutRect {
        LayoutRect::new((0, 0), (100, 100))
    }

    fn scene_with(views: &[ViewId]) -> PresentedScene {
        let mut scene = PresentedScene::default();
        for view in views {
            scene.set_view(
                *view,
                rect(),
                rect(),
                "DP-1".to_owned(),
                false,
                PresentedAppearance::new(
                    crate::shell::appearance::AppearanceDecision::default(),
                    sweets_config::BlurConfig::default(),
                    0,
                    sweets_config::CornerRadius::default(),
                    sweets_config::ViewOpacity::OPAQUE,
                    sweets_config::ViewDim::NONE,
                    None,
                ),
            );
        }
        scene
    }

    #[test]
    fn forgetting_a_view_keeps_every_part_of_the_sample_consistent() {
        let gone = ViewId::for_test(1);
        let survivor = ViewId::for_test(2);
        let mut scene = scene_with(&[gone, survivor]);
        scene.hold(
            vec![gone, survivor],
            Some(gone),
            vec![PresentedCover {
                view: gone,
                kind: CoverKind::Maximized,
            }],
            vec![gone, survivor],
            Some(SpecialPresentation {
                output_name: "DP-1".to_owned(),
                bounds: rect(),
            }),
        );
        scene.forget(gone, Some(survivor));
        // Membership, cover, special membership and geometry drop together,
        // and focus moves rather than dangling on a view that is gone.
        assert_eq!(scene.order(), Some([survivor].as_slice()));
        assert_eq!(scene.covers(), Some([].as_slice()));
        assert_eq!(scene.is_special(gone), Some(false));
        assert_eq!(scene.is_special(survivor), Some(true));
        assert_eq!(scene.focus(), Some(Some(survivor)));
        assert!(scene.view(gone).is_none());
        assert!(scene.view(survivor).is_some());
    }

    #[test]
    fn releasing_the_held_sample_keeps_retained_view_geometry() {
        let minimized = ViewId::for_test(1);
        let ordinary = ViewId::for_test(2);
        let mut scene = scene_with(&[minimized, ordinary]);
        scene.hold(
            vec![minimized, ordinary],
            Some(ordinary),
            Vec::new(),
            Vec::new(),
            None,
        );
        scene.release_held(|view_id| view_id == minimized);
        // The global sample is gone, so membership queries fall back to live
        // state, but the retained view keeps a restore source.
        assert!(!scene.is_held());
        assert_eq!(scene.order(), None);
        assert_eq!(scene.focus(), None);
        assert_eq!(scene.is_special(minimized), None);
        assert!(scene.view(minimized).is_some());
        assert!(scene.view(ordinary).is_none());
    }

    #[test]
    fn forgetting_a_view_without_a_held_sample_still_drops_its_geometry() {
        let gone = ViewId::for_test(1);
        let mut scene = scene_with(&[gone]);
        scene.forget(gone, None);
        assert!(scene.view(gone).is_none());
    }
}
