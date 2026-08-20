use std::time::Duration;

use smithay::utils::Rectangle;

use crate::{animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect};

use super::{
    ShellState,
    hit_test::SceneDamage,
    motion::transform_layout_rect,
    visibility_fade::{VisibilityDirection, WindowVisibilityFade},
};

#[derive(Clone)]
pub(super) struct SpecialWorkspaceIntent {
    pub(super) showing: bool,
    pub(super) output_name: String,
    pub(super) output_bounds: LayoutRect,
    pub(super) spec: sweets_config::SpecialWorkspaceAnimationSpec,
}

impl ShellState {
    pub(super) fn queue_special_workspace_transition(&mut self, showing: bool) {
        let spec = self.animations.special_workspace();
        if !self.animations.enabled() || !spec.enabled() || spec.duration().is_zero() {
            self.settle_special_workspace_transition();
            return;
        }
        let context = if showing {
            self.desktop.special_workspace_output()
        } else {
            self.presented_special_output()
        };
        let Some((output_name, output_bounds)) = context else {
            self.settle_special_workspace_transition();
            return;
        };
        self.pending_special_workspace_transition = Some(SpecialWorkspaceIntent {
            showing,
            output_name: output_name.to_owned(),
            output_bounds,
            spec,
        });
    }

    pub(super) fn handoff_special_workspace_transition(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
    ) -> bool {
        let Some(intent) = self.pending_special_workspace_transition.take() else {
            return false;
        };
        let order = if intent.showing {
            target_order
        } else {
            source_order
        };
        let visuals = order
            .iter()
            .copied()
            .filter(|id| self.desktop.special_workspace_contains(*id))
            .filter_map(|id| {
                let (outer, content) = self.presented_target(id)?;
                Some(SpecialWorkspaceVisual { id, outer, content })
            })
            .collect::<Vec<_>>();
        let previous = self.special_workspace_transition.take();
        let generation = self.next_open_generation;
        self.next_open_generation = self.next_open_generation.next();
        self.special_workspace_transition =
            SpecialWorkspaceTransition::new(generation, intent, visuals, previous.as_ref());
        self.special_workspace_transition.is_some()
    }

    pub(crate) fn settle_special_workspace_transition(&mut self) -> bool {
        let active = self.special_workspace_transition.take().is_some();
        let pending = self.pending_special_workspace_transition.take().is_some();
        active || pending
    }

    pub(crate) fn settle_special_workspace_transform(&mut self) -> bool {
        if self
            .special_workspace_transition
            .as_ref()
            .is_none_or(|transition| !transition.is_transform())
        {
            return false;
        }
        self.settle_special_workspace_transition()
    }

    pub(super) fn special_workspace_transition_geometry(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str, LayoutRect)> {
        let transition = self.special_workspace_transition.as_ref()?;
        let (outer, content) = transition.geometry(id)?;
        Some((
            outer,
            content,
            transition.output_name(),
            transition.output_bounds(),
        ))
    }

    pub(super) fn special_workspace_scene_sample(
        &self,
        id: ViewId,
    ) -> Option<SpecialWorkspaceSceneSample> {
        self.special_workspace_transition.as_ref()?.scene_sample(id)
    }

    pub(super) fn special_workspace_transition_contains(&self, id: ViewId) -> bool {
        self.special_workspace_transition
            .as_ref()
            .is_some_and(|transition| transition.contains(id))
    }

    pub(super) fn special_workspace_transition_order(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.special_workspace_transition
            .iter()
            .flat_map(SpecialWorkspaceTransition::order)
    }

    pub(super) fn special_workspace_transition_output(&self) -> Option<(&str, LayoutRect)> {
        self.special_workspace_transition
            .as_ref()
            .map(|transition| (transition.output_name(), transition.output_bounds()))
    }

    pub(super) fn special_workspace_transition_visibility(&self, scene: bool) -> Option<f32> {
        self.special_workspace_transition
            .as_ref()
            .map(|transition| transition.visibility(scene))
    }

    pub(super) fn prepare_special_workspace_transition_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        self.special_workspace_transition
            .as_mut()
            .filter(|transition| transition.output_name() == output_name)
            .is_some_and(|transition| transition.prepare(sampled_at))
    }

    pub(super) fn accept_special_workspace_transition_frame(&mut self, output_name: &str) -> bool {
        let accepted = self
            .special_workspace_transition
            .as_ref()
            .is_some_and(|transition| {
                transition.output_name() == output_name && transition.has_pending_sample()
            });
        let completed = self
            .special_workspace_transition
            .as_mut()
            .filter(|transition| transition.output_name() == output_name)
            .is_some_and(SpecialWorkspaceTransition::accept);
        if completed {
            self.special_workspace_transition = None;
        }
        accepted
    }

    pub(super) fn special_workspace_transition_paces_output(&self, output_name: &str) -> bool {
        self.special_workspace_transition
            .as_ref()
            .is_some_and(|transition| transition.output_name() == output_name)
    }

    pub(super) fn special_workspace_transition_damage(&self) -> Option<SceneDamage> {
        self.special_workspace_transition.as_ref()?.damage()
    }

    pub(super) fn special_workspace_transition_generation(&self) -> Option<TransitionGeneration> {
        self.special_workspace_transition
            .as_ref()
            .map(SpecialWorkspaceTransition::generation)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct SpecialWorkspaceVisual {
    pub(super) id: ViewId,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SpecialWorkspaceSceneSample {
    pub(super) generation: TransitionGeneration,
    pub(super) outer: LayoutRect,
    pub(super) content: LayoutRect,
    pub(super) geometry_outer: LayoutRect,
    pub(super) geometry_content: LayoutRect,
    pub(super) visibility: f32,
    pub(super) scale: f64,
    pub(super) offset: (i32, i32),
    pub(super) effect: sweets_config::WindowAnimationType,
}

/// Showing or hiding the special workspace moves every window it holds
/// between present and hidden together, which is the visibility transition
/// applied to a group rather than to one image. The shared machine in
/// [`super::visibility_fade`] carries the timing and the whole-object sample;
/// this type owns the membership, the output it covers, and the per-window
/// projection of that one sample.
pub(super) struct SpecialWorkspaceTransition {
    output_name: String,
    output_bounds: LayoutRect,
    visuals: Vec<SpecialWorkspaceVisual>,
    fade: WindowVisibilityFade,
}

impl SpecialWorkspaceTransition {
    pub(super) fn new(
        generation: TransitionGeneration,
        intent: SpecialWorkspaceIntent,
        visuals: Vec<SpecialWorkspaceVisual>,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if intent.output_bounds.size.0 <= 0 || intent.output_bounds.size.1 <= 0 {
            return None;
        }
        // A reversal that finds a compatible transition still running resumes
        // from the sample the user last saw, not from a fresh endpoint.
        let from = previous
            .filter(|previous| previous.compatible_with(&intent, &visuals))
            .map_or(if intent.showing { 0.0 } else { 1.0 }, |previous| {
                previous.visibility(false)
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
                intent.spec.visual(),
                from,
                direction,
            ),
        })
    }

    pub(super) fn prepare(&mut self, sampled_at: Duration) -> bool {
        self.fade.prepare(sampled_at)
    }

    /// Returns true once the visible or hidden endpoint has been accepted.
    pub(super) fn accept(&mut self) -> bool {
        self.fade.accept()
    }

    pub(super) fn output_name(&self) -> &str {
        &self.output_name
    }

    pub(super) const fn output_bounds(&self) -> LayoutRect {
        self.output_bounds
    }

    pub(super) const fn generation(&self) -> TransitionGeneration {
        self.fade.generation()
    }

    pub(super) const fn has_pending_sample(&self) -> bool {
        self.fade.has_pending()
    }

    pub(super) fn contains(&self, id: ViewId) -> bool {
        self.visuals.iter().any(|visual| visual.id == id)
    }

    pub(super) fn geometry(&self, id: ViewId) -> Option<(LayoutRect, LayoutRect)> {
        self.visuals
            .iter()
            .find(|visual| visual.id == id)
            .map(|visual| (visual.outer, visual.content))
    }

    pub(super) fn order(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.visuals.iter().map(|visual| visual.id)
    }

    /// The scene sample includes the frame in flight; the accepted one is the
    /// last the renderer took, which is what an interruption must resume from.
    pub(super) fn visibility(&self, scene: bool) -> f32 {
        if scene {
            self.fade.scene_sample().alpha
        } else {
            self.fade.accepted_sample().alpha
        }
    }

    /// Projects the one whole-object sample onto a member of the group. Each
    /// window scales and slides about its own rectangle, so the shared sample
    /// supplies the progress and every window supplies its own anchor.
    pub(super) fn scene_sample(&self, id: ViewId) -> Option<SpecialWorkspaceSceneSample> {
        let visual = self.visuals.iter().find(|visual| visual.id == id)?;
        let sample = self.fade.scene_sample();
        Some(SpecialWorkspaceSceneSample {
            generation: sample.generation,
            outer: visual.outer,
            content: visual.content,
            geometry_outer: transform_layout_rect(
                visual.outer,
                visual.outer,
                sample.scale,
                sample.offset,
            )
            .unwrap_or(visual.outer),
            geometry_content: transform_layout_rect(
                visual.content,
                visual.outer,
                sample.scale,
                sample.offset,
            )
            .unwrap_or(visual.content),
            visibility: sample.alpha,
            scale: sample.scale,
            offset: sample.offset,
            effect: sample.effect,
        })
    }

    /// The overlay covers its whole output, so its damage is the output rather
    /// than any one window's swept extent.
    pub(super) fn damage(&self) -> Option<SceneDamage> {
        self.fade.damage_over(
            Rectangle::new(
                self.output_bounds.location.into(),
                self.output_bounds.size.into(),
            ),
            &self.output_name,
            false,
        )
    }

    fn is_transform(&self) -> bool {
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
        desktop::{DesktopState, OutputDescriptor, OutputIdentity},
        layout::LayoutRect,
        shell::ShellState,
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
        assert_eq!(endpoint.visibility, 0.0);
        assert_eq!(endpoint.offset, (0, 40));
        assert!(transition.accept());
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
            "sweets.animations({ enabled = true, special_workspace = { type = 'fade', duration = 100, curve = { 0, 0, 1, 1 } } })",
        );
        assert!(shell.toggle_special_workspace().switched);
        assert!(shell.special_workspace_visible());
        assert!(shell.workspace_transition_paces_output("test"));
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.0)
        );

        assert!(shell.prepare_workspace_transition_frame("test", Duration::ZERO));
        assert!(shell.accept_workspace_transition_frame("test"));
        assert!(shell.prepare_workspace_transition_frame("test", Duration::from_millis(50)));
        assert!(shell.accept_workspace_transition_frame("test"));
        assert_eq!(
            shell.special_workspace_transition_visibility(false),
            Some(0.5)
        );

        assert!(shell.toggle_special_workspace().switched);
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
        assert!(shell.toggle_special_workspace().switched);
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
            assert!(shell.toggle_special_workspace().switched);
            assert!(shell.special_workspace_visible());
            assert!(!shell.workspace_transition_paces_output("test"));
            assert_eq!(shell.special_workspace_transition_visibility(false), None);
        }
    }
}
