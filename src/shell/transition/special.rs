use std::time::Duration;

use smithay::utils::Rectangle;

use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};

use super::{
    motion::transform_layout_rect,
    visibility::{ResolvedVisibility, VisibilityDirection, WindowVisibilityFade},
};

use crate::shell::{ShellState, hit_test::SceneDamage};

#[derive(Clone)]
pub(in crate::shell) struct SpecialWorkspaceIntent {
    pub(in crate::shell) showing: bool,
    pub(in crate::shell) output_name: String,
    pub(in crate::shell) output_bounds: LayoutRect,
    pub(in crate::shell) spec: sweets_config::SpecialWorkspaceAnimationSpec,
}

impl ShellState {
    pub(in crate::shell) fn finish_special_workspace_change(&mut self, was_visible: bool) {
        if was_visible && !self.desktop.special_workspace_visible() {
            self.queue_special_workspace_transition(false);
        }
    }

    pub(in crate::shell) fn queue_special_workspace_transition(&mut self, showing: bool) {
        let spec = self.animations.special_workspace();
        if !self.animations.enabled() || !spec.enabled() || spec.duration().is_zero() {
            tracing::debug!(
                showing,
                "special workspace will not animate: its animation is disabled"
            );
            self.settle_special_workspace_transition();
            return;
        }
        let context = if showing {
            self.desktop.special_workspace_output()
        } else {
            self.presented_special_output()
        };
        let Some((output_name, output_bounds)) = context else {
            tracing::debug!(
                showing,
                "special workspace will not animate: no output presents it"
            );
            self.settle_special_workspace_transition();
            return;
        };
        self.presentation.pending_special = Some(SpecialWorkspaceIntent {
            showing,
            output_name: output_name.to_owned(),
            output_bounds,
            spec,
        });
    }

    pub(in crate::shell) fn handoff_special_workspace_transition(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
    ) -> bool {
        let Some(intent) = self.presentation.pending_special.take() else {
            let Some(output) = self.desktop.special_workspace_output_name() else {
                return false;
            };
            if !self
                .presentation
                .special
                .as_ref()
                .is_some_and(|active| active.output_name() == output)
            {
                return false;
            }
            let visuals = self.special_workspace_visuals(target_order);
            if let Some(active) = self.presentation.special.as_mut() {
                active.visuals = visuals;
                tracing::debug!(
                    members = active.visuals.len(),
                    "rebased special transition membership at handoff"
                );
            }
            return true;
        };
        let order = if intent.showing {
            target_order
        } else {
            source_order
        };
        let visuals = self.special_workspace_visuals(order);
        let previous = self.presentation.special.take();
        let generation = self.next_generation();
        self.presentation.special =
            SpecialWorkspaceTransition::new(generation, intent, visuals, previous.as_ref());
        self.presentation.special.is_some()
    }

    fn special_workspace_visuals(&self, order: &[ViewId]) -> Vec<SpecialWorkspaceVisual> {
        order
            .iter()
            .copied()
            .filter(|id| self.desktop.special_workspace_contains(*id))
            .filter_map(|id| {
                let (outer, content) = self.presented_target(id)?;
                Some(SpecialWorkspaceVisual { id, outer, content })
            })
            .collect()
    }

    pub(crate) fn settle_special_workspace_transition(&mut self) -> bool {
        let active = self.presentation.special.take().is_some();
        let pending = self.presentation.pending_special.take().is_some();
        active || pending
    }

    pub(in crate::shell) fn special_workspace_transition_geometry(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str, LayoutRect)> {
        let transition = self.presentation.special.as_ref()?;
        let (outer, content) = transition.geometry(id)?;
        Some((
            outer,
            content,
            transition.output_name(),
            transition.output_bounds(),
        ))
    }

    pub(in crate::shell) fn special_workspace_scene_sample(
        &self,
        id: ViewId,
    ) -> Option<SpecialWorkspaceSceneSample> {
        self.presentation.special.as_ref()?.scene_sample(id)
    }

    pub(in crate::shell) fn special_workspace_transition_contains(&self, id: ViewId) -> bool {
        self.presentation
            .special
            .as_ref()
            .is_some_and(|transition| transition.contains(id))
    }

    pub(in crate::shell) fn special_workspace_transition_order(
        &self,
    ) -> impl Iterator<Item = ViewId> + '_ {
        self.presentation
            .special
            .iter()
            .flat_map(SpecialWorkspaceTransition::order)
    }

    pub(in crate::shell) fn special_workspace_transition_output(
        &self,
    ) -> Option<(&str, LayoutRect)> {
        self.presentation
            .special
            .as_ref()
            .map(|transition| (transition.output_name(), transition.output_bounds()))
    }

    pub(in crate::shell) fn special_workspace_transition_visibility(
        &self,
        scene: bool,
    ) -> Option<f32> {
        self.presentation
            .special
            .as_ref()
            .map(|transition| transition.visibility(scene))
    }

    pub(in crate::shell) fn prepare_special_workspace_transition_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        self.presentation
            .special
            .as_mut()
            .filter(|transition| transition.output_name() == output_name)
            .is_some_and(|transition| transition.prepare(sampled_at))
    }

    pub(in crate::shell) fn accept_special_workspace_transition_frame(
        &mut self,
        output_name: &str,
    ) -> bool {
        let accepted = self
            .presentation
            .special
            .as_ref()
            .is_some_and(|transition| {
                transition.output_name() == output_name && transition.has_pending_sample()
            });
        let completed = self
            .presentation
            .special
            .as_mut()
            .filter(|transition| transition.output_name() == output_name)
            .is_some_and(SpecialWorkspaceTransition::accept);
        if completed {
            self.presentation.special = None;
        }
        accepted
    }

    pub(in crate::shell) fn special_workspace_transition_paces_output(
        &self,
        output_name: &str,
    ) -> bool {
        self.presentation
            .special
            .as_ref()
            .is_some_and(|transition| transition.output_name() == output_name)
    }

    pub(in crate::shell) fn special_workspace_transition_damage(&self) -> Option<SceneDamage> {
        self.presentation.special.as_ref()?.damage()
    }

    pub(in crate::shell) fn special_workspace_transition_generation(
        &self,
    ) -> Option<TransitionGeneration> {
        self.presentation
            .special
            .as_ref()
            .map(SpecialWorkspaceTransition::generation)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::shell) struct SpecialWorkspaceVisual {
    pub(in crate::shell) id: ViewId,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::shell) struct SpecialWorkspaceSceneSample {
    pub(in crate::shell) generation: TransitionGeneration,
    pub(in crate::shell) outer: LayoutRect,
    pub(in crate::shell) content: LayoutRect,
    pub(in crate::shell) geometry_outer: LayoutRect,
    pub(in crate::shell) visibility: f32,
    pub(in crate::shell) scale: f64,
    pub(in crate::shell) offset: (i32, i32),
    pub(in crate::shell) effect: sweets_config::WindowAnimationType,
}

/// showing or hiding the special workspace moves every window it holds between present and hidden
/// together, which is the visibility transition applied to a group rather than to one image.
pub(in crate::shell) struct SpecialWorkspaceTransition {
    output_name: String,
    output_bounds: LayoutRect,
    visuals: Vec<SpecialWorkspaceVisual>,
    fade: WindowVisibilityFade,
}

impl SpecialWorkspaceTransition {
    pub(in crate::shell) fn new(
        generation: TransitionGeneration,
        intent: SpecialWorkspaceIntent,
        visuals: Vec<SpecialWorkspaceVisual>,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if intent.output_bounds.size.0 <= 0 || intent.output_bounds.size.1 <= 0 {
            return None;
        }
        // a reversal that finds a compatible transition still running resumes
        // from the sample the user last saw, not from a fresh endpoint.
        let from = previous
            .filter(|previous| previous.compatible_with(&intent, &visuals))
            .map_or(if intent.showing { 0.0 } else { 1.0 }, |previous| {
                previous.fade.accepted_progress()
            });
        let direction = if intent.showing {
            VisibilityDirection::In
        } else {
            VisibilityDirection::Out
        };
        Some(Self {
            output_name: intent.output_name,
            output_bounds: intent.output_bounds,
            visuals,
            fade: WindowVisibilityFade::travelling(
                generation,
                intent.output_bounds,
                // the overlay covers the whole output, so an `auto` slide
                // measures the output against itself and travels its own
                // width or height to clear the edge
                ResolvedVisibility::measured(
                    intent.spec.visual(),
                    intent.output_bounds,
                    intent.output_bounds,
                    intent.output_bounds,
                    intent.output_bounds,
                    // the overlay lies along all four edges, so it derives
                    // nothing and no corner is ever tied
                    crate::layout::SlideTie::Horizontal,
                ),
                from,
                direction,
            )
            .with_transform_overshoot(),
        })
    }

    pub(in crate::shell) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    /// returns true once the visible or hidden endpoint has been accepted.
    pub(in crate::shell) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(in crate::shell) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(in crate::shell) const fn output_bounds(&self) -> LayoutRect {
        self.output_bounds
    }

    pub(in crate::shell) const fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(in crate::shell) const fn has_pending_sample(&self) -> bool {
        self.fade.has_pending()
    }

    pub(in crate::shell) fn contains(&self, id: ViewId) -> bool {
        self.visuals.iter().any(|visual| visual.id == id)
    }

    pub(in crate::shell) fn geometry(&self, id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        self.visuals
            .iter()
            .find(|visual| visual.id == id)
            .map(|visual| (visual.outer, visual.content))
    }

    pub(in crate::shell) fn order(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.visuals.iter().map(|visual| visual.id)
    }

    /// bounded progress for the overlay's dimming and backdrop
    pub(in crate::shell) fn visibility(&self, scene: bool) -> f32 {
        self.fade.visibility(scene)
    }

    /// projects the one whole-object sample onto a member of the group. Each
    /// window scales and slides about its own rectangle, so the shared sample
    /// supplies the progress and every window supplies its own anchor.
    pub(in crate::shell) fn scene_sample(&self, id: ViewId) -> Option<SpecialWorkspaceSceneSample> {
        let visual = self.visuals.iter().find(|visual| visual.id == id)?;
        let sample = self.fade.scene_sample();
        let scale = self.fade.scene_scale(visual.outer);
        Some(SpecialWorkspaceSceneSample {
            generation: sample.generation,
            outer: visual.outer,
            content: visual.content,
            geometry_outer: transform_layout_rect(visual.outer, visual.outer, scale, sample.offset)
                .unwrap_or(visual.outer),
            visibility: sample.alpha,
            scale,
            offset: sample.offset,
            effect: sample.effect,
        })
    }

    /// the overlay covers its whole output, so its damage is the output rather
    /// than any one window's swept extent.
    pub(in crate::shell) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage_over(
            Rectangle::new(
                self.output_bounds.location.into(),
                self.output_bounds.size.into(),
            ),
            &self.output_name,
            false,
        )
    }

    pub(in crate::shell) fn is_transform(&self) -> bool {
        self.fade.effect() != sweets_config::WindowAnimationType::Fade
    }

    fn compatible_with(
        &self,
        intent: &SpecialWorkspaceIntent,
        visuals: &[SpecialWorkspaceVisual],
    ) -> bool {
        self.output_name == intent.output_name
            && self.output_bounds == intent.output_bounds
            && self.visuals == visuals
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, time::Duration};

    use super::{SpecialWorkspaceIntent, SpecialWorkspaceTransition, SpecialWorkspaceVisual};
    use crate::{
        animation::TransitionGeneration,
        desktop::{DesktopState, OutputDescriptor, OutputIdentity, ViewId},
        layout::LayoutRect,
        shell::{SceneElement, ShellState},
    };

    fn spec(effect: &str) -> sweets_config::SpecialWorkspaceAnimationSpec {
        sweets_config::load_source(
            Path::new("/test/special-workspace-animation.lua"),
            format!(
                "sweets.animations({{ special_workspace = {{ type = '{effect}', scale = 0.8, direction = 'down', distance = 40, duration = 100, curve = {{ 0, 0, 1, 1 }} }} }})"
            )
            .as_bytes(),
        )
        .expect("valid special workspace animation")
        .animations()
        .special_workspace()
    }

    fn visual() -> SpecialWorkspaceVisual {
        let mut desktop = DesktopState::default();
        let id = desktop.create_view(false).expect("view id");
        SpecialWorkspaceVisual {
            id,
            outer: LayoutRect::new((10, 20), (100, 80)),
            content: LayoutRect::new((14, 24), (92, 72)),
        }
    }

    fn intent(showing: bool, effect: &str) -> SpecialWorkspaceIntent {
        SpecialWorkspaceIntent {
            showing,
            output_name: "test".to_owned(),
            output_bounds: LayoutRect::new((0, 0), (800, 600)),
            spec: spec(effect),
        }
    }

    fn shell(source: &str) -> ShellState {
        let config = sweets_config::load_source(
            Path::new("/test/special-workspace-shell.lua"),
            source.as_bytes(),
        )
        .expect("valid shell animation config");
        let mut shell = ShellState::new(&config);
        shell.sync_output_topology(vec![OutputDescriptor::new(
            OutputIdentity::new("test", "test", "test", "test"),
            "test".to_owned(),
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        shell
    }

    fn curve_intent(showing: bool, effect: &str, curve: &str) -> SpecialWorkspaceIntent {
        let mut intent = intent(showing, effect);
        intent.spec = sweets_config::load_source(
            Path::new("/test/special-curve.lua"),
            format!(
                "sweets.animations({{ special_workspace = {{ type = '{effect}', scale = 0.2, direction = 'down', distance = 40, duration = 100, curve = {{ {curve} }} }} }})"
            ).as_bytes(),
        )
        .expect("valid special curve")
        .animations()
        .special_workspace();
        intent
    }

    #[test]
    fn overshooting_reversal_preserves_accepted_transform_before_preparing_a_frame() {
        for effect in ["slide", "slide_fade", "zoom"] {
            let visual = visual();
            let make_intent = |showing| curve_intent(showing, effect, "0.34, 1.56, 0.64, 1");
            let mut showing = SpecialWorkspaceTransition::new(
                TransitionGeneration::FIRST,
                make_intent(true),
                vec![visual],
                None,
            )
            .expect("show transition");
            assert!(showing.prepare(Duration::ZERO));
            assert!(!showing.accept());
            assert!(showing.prepare(Duration::from_millis(50)));
            let accepted = showing.scene_sample(visual.id).expect("accepted pose");
            assert!(accepted.scale > 1.0 || accepted.offset.1 < 0);
            assert!(!showing.accept());
            assert!(showing.prepare(Duration::from_millis(75)));
            let pending = showing.scene_sample(visual.id).expect("pending pose");
            assert_ne!(pending.geometry_outer, accepted.geometry_outer);
            let mut hiding = SpecialWorkspaceTransition::new(
                TransitionGeneration::FIRST.next(),
                make_intent(false),
                vec![visual],
                Some(&showing),
            )
            .expect("reversal");
            let source = hiding.scene_sample(visual.id).expect("held reversal pose");
            assert_eq!(source.geometry_outer, accepted.geometry_outer);
            assert_eq!(source.scale, accepted.scale);
            assert_eq!(source.offset, accepted.offset);
            assert_eq!(source.visibility, 1.0);
            assert_eq!(hiding.visibility(false), 1.0);
            assert!(hiding.prepare(Duration::from_millis(75)));
            assert_eq!(
                hiding
                    .scene_sample(visual.id)
                    .expect("source")
                    .geometry_outer,
                accepted.geometry_outer
            );
            assert!(!hiding.accept());
            assert!(hiding.prepare(Duration::from_millis(174)));
            assert!(!hiding.accept());
            assert!(hiding.prepare(Duration::from_millis(175)));
            assert!(hiding.accept());
        }
    }

    #[test]
    fn hidden_overshoot_reversal_retains_negative_accepted_progress() {
        for effect in ["slide", "slide_fade", "zoom"] {
            let visual = visual();
            let mut hiding = SpecialWorkspaceTransition::new(
                TransitionGeneration::FIRST,
                curve_intent(false, effect, "0.34, 1.56, 0.64, 1"),
                vec![visual],
                None,
            )
            .expect("hide transition");
            assert!(hiding.prepare(Duration::ZERO));
            assert!(!hiding.accept());
            assert!(hiding.prepare(Duration::from_millis(50)));
            let accepted = hiding.scene_sample(visual.id).expect("accepted pose");
            assert!(!hiding.accept());
            let progress = hiding.fade.accepted_progress();
            assert!(progress < 0.0);
            assert!(hiding.prepare(Duration::from_millis(75)));
            let showing = SpecialWorkspaceTransition::new(
                TransitionGeneration::FIRST.next(),
                curve_intent(true, effect, "0.34, 1.56, 0.64, 1"),
                vec![visual],
                Some(&hiding),
            )
            .expect("reverse hide");
            let source = showing.scene_sample(visual.id).expect("source pose");
            assert_eq!(showing.fade.accepted_progress(), progress);
            assert_eq!(source.geometry_outer, accepted.geometry_outer);
            assert_eq!(source.offset, accepted.offset);
            assert_eq!(source.scale, accepted.scale);
            assert_eq!(showing.visibility(false), 0.0);
        }
    }

    #[test]
    fn extreme_zoom_guards_each_member_without_falling_back_to_full_size() {
        let small = visual();
        let mut large = small;
        large.id = ViewId::for_test(small.id.number() + 1);
        large.outer = LayoutRect::new((0, 0), (600, 400));
        large.content = large.outer;
        let mut showing = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            curve_intent(true, "zoom", "0.2, -4, 0.8, -4"),
            vec![small, large],
            None,
        )
        .expect("show transition");
        assert!(showing.prepare(Duration::ZERO));
        assert!(!showing.accept());
        assert!(showing.prepare(Duration::from_millis(50)));
        for visual in [small, large] {
            let sample = showing.scene_sample(visual.id).expect("guarded member");
            assert!(sample.scale.is_finite() && sample.scale > 0.0);
            assert_eq!(
                sample
                    .geometry_outer
                    .size
                    .0
                    .min(sample.geometry_outer.size.1),
                1
            );
            assert_ne!(sample.geometry_outer, visual.outer);
            assert_eq!(sample.visibility, 0.0);
        }
        assert_eq!(showing.visibility(true), 0.0);
    }

    #[test]
    fn show_has_exact_source_midpoint_and_endpoint_samples() {
        let visual = visual();
        let mut transition = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(true, "zoom"),
            vec![visual],
            None,
        )
        .expect("valid transition");

        assert!(transition.prepare(Duration::ZERO));
        let source = transition.scene_sample(visual.id).expect("source sample");
        assert_eq!(source.visibility, 0.0);
        assert_eq!(source.scale, 0.8);
        assert!(!transition.accept());

        assert!(transition.prepare(Duration::from_millis(50)));
        let midpoint = transition.scene_sample(visual.id).expect("midpoint");
        assert_eq!(midpoint.visibility, 0.5);
        assert_eq!(midpoint.scale, 0.9);
        assert!(!transition.accept());

        assert!(transition.prepare(Duration::from_millis(100)));
        let endpoint = transition.scene_sample(visual.id).expect("endpoint");
        assert_eq!(endpoint.visibility, 1.0);
        assert_eq!(endpoint.scale, 1.0);
        assert!(transition.accept());
    }

    #[test]
    fn hide_reverses_slide_to_the_configured_hidden_endpoint() {
        let visual = visual();
        let mut transition = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(false, "slide"),
            vec![visual],
            None,
        )
        .expect("valid transition");

        assert!(transition.prepare(Duration::ZERO));
        assert_eq!(
            transition
                .scene_sample(visual.id)
                .map(|sample| sample.offset),
            Some((0, 0))
        );
        assert!(!transition.accept());
        assert!(transition.prepare(Duration::from_millis(100)));
        let endpoint = transition.scene_sample(visual.id).expect("endpoint");
        // a plain slide carries its windows out whole rather than dissolving
        // them, so the drawn alpha holds while the offset does the leaving
        assert_eq!(endpoint.visibility, 1.0);
        assert_eq!(endpoint.offset, (0, 40));
        // the dimmer behind them still follows the raw progress, which is what
        // a reversal resumes from
        assert_eq!(transition.visibility(true), 0.0);
        assert!(transition.accept());
    }

    /// `slide_fade` is the one bit that asks a slide for the shared machine's
    /// alpha as well as its offset
    #[test]
    fn a_slide_fade_travels_and_dissolves_together() {
        let visual = visual();
        let mut transition = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(false, "slide_fade"),
            vec![visual],
            None,
        )
        .expect("valid transition");

        assert!(transition.prepare(Duration::ZERO));
        assert!(!transition.accept());
        assert!(transition.prepare(Duration::from_millis(50)));
        let midpoint = transition.scene_sample(visual.id).expect("midpoint");
        assert_eq!(midpoint.visibility, 0.5);
        assert_eq!(midpoint.offset, (0, 20));
    }

    #[test]
    fn reversal_starts_from_last_accepted_not_pending_visibility() {
        let visual = visual();
        let mut showing = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(true, "fade"),
            vec![visual],
            None,
        )
        .expect("valid transition");
        assert!(showing.prepare(Duration::ZERO));
        assert!(!showing.accept());
        assert!(showing.prepare(Duration::from_millis(50)));
        assert!(!showing.accept());
        assert_eq!(showing.visibility(false), 0.5);
        assert!(showing.prepare(Duration::from_millis(75)));
        assert_eq!(showing.visibility(true), 0.75);

        let mut hiding = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST.next(),
            intent(false, "fade"),
            vec![visual],
            Some(&showing),
        )
        .expect("compatible reversal");
        assert!(hiding.prepare(Duration::from_millis(75)));
        assert_eq!(hiding.visibility(true), 0.5);
        assert!(!hiding.accept());
        assert!(hiding.prepare(Duration::from_millis(125)));
        assert_eq!(hiding.visibility(true), 0.25);
        assert!(!hiding.accept());
        assert!(hiding.prepare(Duration::from_millis(175)));
        assert_eq!(hiding.visibility(true), 0.0);
        assert!(hiding.accept());
    }

    #[test]
    fn empty_workspace_still_owns_dim_progress_and_damage() {
        let mut transition = SpecialWorkspaceTransition::new(
            TransitionGeneration::FIRST,
            intent(true, "fade"),
            Vec::new(),
            None,
        )
        .expect("the dim overlay is independently visible");
        assert!(transition.prepare(Duration::ZERO));
        assert_eq!(transition.visibility(true), 0.0);
        assert!(transition.damage().is_some());
        assert!(!transition.accept());
        assert!(transition.prepare(Duration::from_millis(100)));
        assert_eq!(transition.visibility(true), 1.0);
        assert!(transition.accept());
    }

    #[test]
    fn shell_toggle_handoffs_empty_overlay_and_reverses_from_accepted_frame() {
        let mut shell = shell(
            "sweets.animations({ enabled = true, special_workspace = { type = 'fade', duration = 100, curve = { 0, 0, 1, 1 } } })\n\
             sweets.blur({ enabled = true, mode = 'optimized' })\n\
             sweets.special({ blur = true, dim = '#00000000' })",
        );
        assert!(
            shell
                .toggle_special_workspace(&sweets_config::SpecialName::default())
                .switched
        );
        assert!(shell.special_workspace_visible());
        assert!(shell.workspace_transition_paces_output("test"));
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.0)
        );
        assert!(shell.special_blur_element().is_none());

        assert!(shell.prepare_workspace_transition_frame("test", Duration::ZERO));
        assert!(shell.accept_workspace_transition_frame("test"));
        assert!(shell.prepare_workspace_transition_frame("test", Duration::from_millis(50)));
        assert!(shell.accept_workspace_transition_frame("test"));
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.5)
        );
        let Some(SceneElement::Blur(blur)) = shell.special_blur_element() else {
            panic!("the halfway special overlay needs its backdrop");
        };
        assert_eq!(blur.mode, sweets_config::BlurMode::Scene);
        assert_eq!(blur.alpha, 0.5);

        assert!(
            shell
                .toggle_special_workspace(&sweets_config::SpecialName::default())
                .switched
        );
        assert!(!shell.special_workspace_visible());
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.5)
        );
        assert!(shell.prepare_workspace_transition_frame("test", Duration::from_millis(50)));
        assert_eq!(
            shell.special_workspace_transition_visibility(true),
            Some(0.5)
        );
        assert!(
            matches!(shell.special_blur_element(), Some(SceneElement::Blur(blur)) if blur.alpha == 0.5)
        );
    }

    #[test]
    fn workspace_change_reverses_special_from_its_accepted_visibility() {
        let mut shell = shell(
            "sweets.animations({ enabled = true, special_workspace = { type = 'fade', duration = 100, curve = { 0, 0, 1, 1 } } })\n\
             sweets.special({ hide_on_workspace_change = true })",
        );
        assert!(
            shell
                .toggle_special_workspace(&sweets_config::SpecialName::default())
                .switched
        );
        assert!(shell.prepare_workspace_transition_frame("test", Duration::ZERO));
        assert!(shell.accept_workspace_transition_frame("test"));
        assert!(shell.prepare_workspace_transition_frame("test", Duration::from_millis(50)));
        assert!(shell.accept_workspace_transition_frame("test"));
        let target = crate::desktop::WorkspaceId::from_number(2).expect("workspace");

        assert!(
            shell
                .switch_workspace(target, sweets_config::WorkspaceShownElsewhere::Select, None)
                .switched
        );

        assert!(!shell.special_workspace_visible());
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.5)
        );
        assert!(shell.prepare_workspace_transition_frame("test", Duration::from_millis(50)));
        assert_eq!(
            shell.special_workspace_transition_visibility(true),
            Some(0.5)
        );
    }

    #[test]
    fn family_reload_settles_special_only_when_its_complete_spec_changes() {
        let mut shell = shell(
            "sweets.animations({ enabled = true, window_move = { duration = 220 }, special_workspace = { duration = 100 } })",
        );
        assert!(
            shell
                .toggle_special_workspace(&sweets_config::SpecialName::default())
                .switched
        );
        assert!(shell.workspace_transition_paces_output("test"));

        let unrelated = sweets_config::load_source(
            Path::new("/test/special-workspace-unrelated-reload.lua"),
            "sweets.animations({ enabled = true, window_move = { duration = 221 }, special_workspace = { duration = 100 } })".as_bytes(),
        )
        .expect("valid unrelated reload")
        .animations();
        shell.replace_animations_config(unrelated);
        assert!(shell.workspace_transition_paces_output("test"));

        let changed = sweets_config::load_source(
            Path::new("/test/special-workspace-changed-reload.lua"),
            "sweets.animations({ enabled = true, window_move = { duration = 221 }, special_workspace = { duration = 101 } })".as_bytes(),
        )
        .expect("valid family reload")
        .animations();
        shell.replace_animations_config(changed);
        assert!(!shell.workspace_transition_paces_output("test"));
    }

    #[test]
    fn disabled_master_family_and_zero_duration_keep_toggle_immediate() {
        for source in [
            "sweets.animations({ enabled = false, special_workspace = { duration = 100 } })",
            "sweets.animations({ enabled = true, special_workspace = { enabled = false, duration = 100 } })",
            "sweets.animations({ enabled = true, special_workspace = { duration = 0 } })",
        ] {
            let mut shell = shell(source);
            assert!(
                shell
                    .toggle_special_workspace(&sweets_config::SpecialName::default())
                    .switched
            );
            assert!(shell.special_workspace_visible());
            assert!(!shell.workspace_transition_paces_output("test"));
            assert_eq!(shell.special_workspace_transition_visibility(false), None);
        }
    }
}
