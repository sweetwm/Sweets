//! one complete sample of what the desktop is presenting.

use std::collections::HashMap;

use super::state::SpecialPresentation;
use crate::desktop::ViewId;
use crate::layout::LayoutRect;
use crate::shell::appearance::PresentedAppearance;

/// how a view was covering its workspace in the presented sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) enum CoverKind {
    Maximized,
    Fullscreen,
    /// one view its layout presents alone, its siblings mapped behind it.
    ///
    /// distinct from `Maximized` because nothing about the view's own state
    /// says it covers - its workspace's layout does - so it stops covering the
    /// moment the layout changes or another view is promoted over it.
    Layout,
}

/// one covering view and the kind of cover it held.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct PresentedCover {
    pub(in crate::shell) view: ViewId,
    pub(in crate::shell) kind: CoverKind,
}

impl PresentedCover {
    /// the views in `covers` holding `kind`.
    pub(in crate::shell) fn views_of(covers: &[Self], kind: CoverKind) -> Vec<ViewId> {
        covers
            .iter()
            .filter(|cover| cover.kind == kind)
            .map(|cover| cover.view)
            .collect()
    }
}

/// one view's presented geometry and appearance.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PresentedView {
    outer: LayoutRect,
    content: LayoutRect,
    output_name: String,
    output_exclusive: bool,
    appearance: PresentedAppearance,
    /// the rectangle the renderer last drew this view at, when that is not the sample above.
    drawn: Option<crate::shell::transition::resize::ResizeGeometry>,
    tabs: Option<crate::desktop::TabBar>,
}

impl PresentedView {
    pub(in crate::shell) fn tabs(&self) -> Option<&crate::desktop::TabBar> {
        self.tabs.as_ref()
    }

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

/// the membership and cover state a transition is moving toward.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TargetMembership {
    pub(super) order: Vec<ViewId>,
    pub(super) focus: Option<ViewId>,
    pub(super) covers: Vec<PresentedCover>,
    pub(super) special: Vec<ViewId>,
    pub(super) special_overlay: Option<SpecialPresentation>,
    pub(super) overview: Option<crate::shell::overview::OverviewPresentation>,
}

impl TargetMembership {
    pub(super) const fn new(
        order: Vec<ViewId>,
        focus: Option<ViewId>,
        covers: Vec<PresentedCover>,
        special: Vec<ViewId>,
        special_overlay: Option<SpecialPresentation>,
        overview: Option<crate::shell::overview::OverviewPresentation>,
    ) -> Self {
        Self {
            order,
            focus,
            covers,
            special,
            special_overlay,
            overview,
        }
    }

    pub(super) fn order(&self) -> &[ViewId] {
        &self.order
    }

    pub(super) fn shift_output(&mut self, output_name: &str, by: (i32, i32)) {
        shift_global_half(
            &mut self.special_overlay,
            &mut self.overview,
            output_name,
            by,
        );
    }

    /// A destroyed view cannot survive in a queued target.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.order.retain(|candidate| *candidate != view_id);
        self.covers.retain(|cover| cover.view != view_id);
        self.special.retain(|candidate| *candidate != view_id);
        if let Some(tiles) = &mut self.overview {
            for tile in tiles {
                tile.views.retain(|candidate| *candidate != view_id);
            }
        }
        if self.focus == Some(view_id) {
            self.focus = replacement_focus;
        }
    }
}

/// an overview tile is re-anchored to its output when it is read, so only the
/// workspace rectangle its views are measured against moves here.
fn shift_global_half(
    special_overlay: &mut Option<SpecialPresentation>,
    overview: &mut Option<crate::shell::overview::OverviewPresentation>,
    output_name: &str,
    by: (i32, i32),
) {
    if let Some(overlay) = special_overlay
        && overlay.output_name == output_name
    {
        overlay.bounds.shift(by);
    }
    for tile in overview.iter_mut().flatten() {
        if tile.output_name == output_name {
            tile.projection.source.shift(by);
        }
    }
}

/// the global half of the sample, present only while a chain holds the desktop.
#[derive(Clone, Debug, Default, PartialEq)]
struct HeldSample {
    drag_strip: Option<crate::desktop::StripGesture>,
    overview_ghost: Option<(ViewId, crate::desktop::overview::TileProjection)>,
    order: Vec<ViewId>,
    focus: Option<ViewId>,
    covers: Vec<PresentedCover>,
    special: Vec<ViewId>,
    special_overlay: Option<SpecialPresentation>,
    overview: Option<crate::shell::overview::OverviewPresentation>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PresentedScene {
    held: Option<HeldSample>,
    pub(super) settled_overview: Option<crate::shell::overview::OverviewPresentation>,
    views: HashMap<ViewId, PresentedView>,
}

impl PresentedScene {
    /// installs the global half. The per-view half is written separately as
    /// each view's geometry is captured or handed off.
    pub(super) fn hold(
        &mut self,
        order: Vec<ViewId>,
        focus: Option<ViewId>,
        covers: Vec<PresentedCover>,
        special: Vec<ViewId>,
        special_overlay: Option<SpecialPresentation>,
        overview: Option<crate::shell::overview::OverviewPresentation>,
    ) {
        self.held = Some(HeldSample {
            drag_strip: None,
            overview_ghost: None,
            order,
            focus,
            covers,
            special,
            special_overlay,
            overview,
        });
    }

    pub(in crate::shell) fn retain_drag_strip(&mut self, gesture: crate::desktop::StripGesture) {
        if let Some(held) = &mut self.held {
            held.drag_strip = Some(gesture);
        }
    }

    pub(in crate::shell) fn drag_strip(&self) -> Option<crate::desktop::StripGesture> {
        self.held.as_ref()?.drag_strip
    }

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

    pub(super) fn overview(&self) -> Option<Option<&crate::shell::overview::OverviewPresentation>> {
        self.held
            .as_ref()
            .map(|held| held.overview.as_ref())
            .or_else(|| self.settled_overview.as_ref().map(Some))
    }

    pub(super) fn overview_ghost(
        &self,
    ) -> Option<(ViewId, crate::desktop::overview::TileProjection)> {
        self.held.as_ref().and_then(|held| held.overview_ghost)
    }

    pub(super) fn retain_overview_ghost(
        &mut self,
        ghost: Option<(ViewId, crate::desktop::overview::TileProjection)>,
    ) {
        if let Some(held) = &mut self.held {
            held.overview_ghost = ghost;
        }
    }

    pub(in crate::shell) fn retain_overview_drag(
        &mut self,
        view: ViewId,
        output: &str,
        workspace: crate::desktop::WorkspaceId,
    ) {
        let Some(tiles) = self.held.as_mut().and_then(|held| held.overview.as_mut()) else {
            return;
        };
        crate::shell::overview::move_view_to_tile(tiles, view, output, workspace);
    }

    pub(super) fn view(&self, view_id: ViewId) -> Option<&PresentedView> {
        self.views.get(&view_id)
    }

    pub(super) fn replace_tab_paints(&mut self, config: sweets_config::TabsConfig) {
        for view in self.views.values_mut() {
            if let Some(tabs) = &mut view.tabs {
                tabs.config = config.clone();
            }
        }
    }

    /// moves everything held on one output by the distance that output moved
    pub(super) fn shift_output(&mut self, output_name: &str, by: (i32, i32)) {
        for view in self.views.values_mut() {
            if view.output_name != output_name {
                continue;
            }
            view.outer.shift(by);
            view.content.shift(by);
            if let Some(drawn) = &mut view.drawn {
                drawn.outer.shift(by);
                drawn.content.shift(by);
            }
        }
        if let Some(held) = &mut self.held {
            shift_global_half(
                &mut held.special_overlay,
                &mut held.overview,
                output_name,
                by,
            );
        }
        shift_global_half(&mut None, &mut self.settled_overview, output_name, by);
    }

    pub(super) fn set_view(
        &mut self,
        view_id: ViewId,
        geometry: (LayoutRect, LayoutRect),
        output_name: String,
        output_exclusive: bool,
        appearance: PresentedAppearance,
        tabs: Option<crate::desktop::TabBar>,
    ) {
        let (outer, content) = geometry;
        self.views.insert(
            view_id,
            PresentedView {
                outer,
                content,
                output_name,
                output_exclusive,
                appearance,
                drawn: None,
                tabs,
            },
        );
    }

    /// records where a transformed transition last drew this view.
    ///
    /// separate from [`Self::set_view`], which clears it: every other caller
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

    /// applies a live appearance decision to a view that is already held.
    ///
    /// a reload or runtime override restyles held windows at their source
    /// geometry without restarting the transaction.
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

    /// removes one view from the sample, keeping every part consistent.
    ///
    /// a destroyed view must leave membership, cover, special membership,
    /// focus and its own geometry together; forgetting it from one place and
    /// not another is what made the sample disagree with itself.
    pub(super) fn forget(&mut self, view_id: ViewId, replacement_focus: Option<ViewId>) {
        self.views.remove(&view_id);
        let Some(held) = self.held.as_mut() else {
            return;
        };
        if held.overview_ghost.is_some_and(|(id, _)| id == view_id) {
            held.overview_ghost = None;
        }
        held.order.retain(|candidate| *candidate != view_id);
        held.covers.retain(|cover| cover.view != view_id);
        held.special.retain(|candidate| *candidate != view_id);
        // A retained departure still needs its source tile until handoff.
        if held.focus == Some(view_id) {
            held.focus = replacement_focus;
        }
    }

    /// drops the held sample and every per-view entry the caller does not
    /// retain. A retained view keeps its geometry as a later restore source.
    pub(super) fn release_held(&mut self, retain: impl Fn(ViewId) -> bool) {
        self.held = None;
        self.views.retain(|view_id, _| retain(*view_id));
    }
}

impl PresentedScene {
    pub(in crate::shell) fn accept_overview(&mut self) {
        let Some(accepted) = self.settled_overview.as_ref() else {
            return;
        };
        if let Some(held) = self
            .held
            .as_mut()
            .and_then(|sample| sample.overview.as_mut())
        {
            for tile in held {
                if let Some(sample) = accepted.iter().find(|sample| {
                    sample.output_name == tile.output_name && sample.workspace == tile.workspace
                }) {
                    tile.projection = sample.projection;
                }
            }
        }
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
                (rect(), rect()),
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
                None,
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
            None,
        );
        scene.forget(gone, Some(survivor));
        // membership, cover, special membership and geometry drop together,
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
            None,
        );
        scene.release_held(|view_id| view_id == minimized);
        // the global sample is gone, so membership queries fall back to live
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

    #[test]
    fn departing_view_keeps_its_held_tile_until_the_target_hands_off() {
        let gone = ViewId::for_test(1);
        let mut tile = crate::desktop::overview::OverviewTile {
            output_name: "DP-1".to_owned(),
            workspace: crate::desktop::WorkspaceId::from_number(1).expect("valid workspace"),
            projection: crate::desktop::overview::TileProjection::fitted(
                rect(),
                smithay::utils::Rectangle::new((0, 0).into(), (50, 50).into()),
                rect(),
                1.0,
            ),
            selected: true,
            views: vec![gone],
        };
        let mut scene = scene_with(&[gone]);
        scene.hold(
            vec![gone],
            Some(gone),
            Vec::new(),
            Vec::new(),
            None,
            Some(vec![tile.clone()]),
        );
        let mut target = super::TargetMembership {
            order: vec![gone],
            focus: Some(gone),
            covers: vec![super::PresentedCover {
                view: gone,
                kind: super::CoverKind::Fullscreen,
            }],
            overview: Some(vec![tile.clone()]),
            ..Default::default()
        };
        scene.forget(gone, None);
        target.forget(gone, None);
        assert_eq!(scene.overview(), Some(Some(&vec![tile.clone()])));
        tile.views.clear();
        assert_eq!(target.overview, Some(vec![tile]));
        assert!(target.covers.is_empty());
    }
    #[test]
    fn a_moved_output_carries_only_its_own_half_of_the_sample() {
        let moved = ViewId::for_test(1);
        let still = ViewId::for_test(2);
        let mut scene = scene_with(&[moved, still]);
        scene.views.get_mut(&still).expect("view").output_name = "DP-2".to_owned();
        scene.set_view_drawn(
            moved,
            Some(crate::shell::transition::resize::ResizeGeometry {
                outer: rect(),
                content: rect(),
            }),
        );
        let overlay = SpecialPresentation {
            output_name: "DP-1".to_owned(),
            bounds: rect(),
        };
        let tile = |output: &str| crate::desktop::overview::OverviewTile {
            output_name: output.to_owned(),
            workspace: crate::desktop::WorkspaceId::from_number(1).expect("workspace"),
            projection: crate::desktop::overview::TileProjection::fitted(
                rect(),
                smithay::utils::Rectangle::from_size((50, 50).into()),
                rect(),
                1.0,
            ),
            selected: true,
            views: Vec::new(),
        };
        let tiles = vec![tile("DP-1"), tile("DP-2")];
        scene.hold(
            vec![moved, still],
            None,
            Vec::new(),
            Vec::new(),
            Some(overlay),
            Some(tiles.clone()),
        );
        scene.settled_overview = Some(tiles);

        scene.shift_output("DP-1", (-30, 5));

        let shifted = LayoutRect::new((-30, 5), (100, 100));
        let view = scene.view(moved).expect("moved view");
        assert_eq!(view.target(), (shifted, shifted));
        let drawn = view.drawn().expect("drawn");
        assert_eq!((drawn.outer, drawn.content), (shifted, shifted));
        assert_eq!(
            scene.view(still).expect("still view").target(),
            (rect(), rect())
        );
        let overlay = scene.special_overlay().flatten().expect("overlay");
        assert_eq!(overlay.bounds, shifted);
        for tiles in [
            scene.overview().flatten().expect("held overview"),
            scene.settled_overview.as_ref().expect("settled overview"),
        ] {
            assert_eq!(tiles[0].projection.source, shifted);
            assert_eq!(tiles[1].projection.source, rect());
        }
    }
}
