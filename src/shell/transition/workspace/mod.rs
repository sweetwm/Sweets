use std::time::Duration;

use crate::{
    desktop::{CycleDirection, ViewId, WorkspaceId},
    layout::LayoutRect,
};

use tracing::debug;

use crate::shell::{ShellState, hit_test::SceneDamage};

mod driven;
mod state;
#[cfg(test)]
mod tests;
use state::Progress;
pub(in crate::shell) use state::WorkspaceTransition;

#[derive(Clone)]
pub(in crate::shell) struct WorkspaceSwitchIntent {
    source: WorkspaceId,
    target: WorkspaceId,
    output_name: String,
    output_bounds: LayoutRect,
    spec: sweets_config::AnimationSpec,
    direction: sweets_config::WorkspaceAnimationDirection,
    step: Option<CycleDirection>,
    progress: Progress,
    preview: Option<crate::desktop::WorkspacePreview>,
    generation: Option<crate::animation::TransitionGeneration>,
}

impl ShellState {
    pub(in crate::shell) fn prepare_workspace_switch_intent(&mut self) {
        let spec = self.animations.workspace_switch();
        if !self.window_animations_enabled()
            || !spec.enabled()
            || spec.duration().is_zero()
            || (self.desktop.special_workspace_active()
                && !self.desktop.special_hides_on_workspace_change())
        {
            debug!("workspace switch will not animate: disabled or the special workspace is up");
            self.settle_numbered_workspace_transitions();
            return;
        }
        let contexts = self.desktop.workspace_contexts();
        if contexts.is_empty() {
            debug!("workspace switch will not animate: no output is showing a workspace");
            self.settle_numbered_workspace_transitions();
            return;
        }
        // arm every output, not only the selected one: a numbered switch
        // resolves to the workspace's own output, and the one that ends up
        // changing is not known until the switch has run. `finish` keeps only
        // the outputs that actually changed.
        for (source, output_name, output_bounds) in contexts {
            if self
                .presentation
                .pending_workspaces
                .iter()
                .any(|intent| intent.output_name == output_name)
            {
                continue;
            }
            self.presentation
                .pending_workspaces
                .push(WorkspaceSwitchIntent {
                    source,
                    target: source,
                    output_name,
                    output_bounds,
                    spec: spec.animation(),
                    direction: spec.direction(),
                    step: None,
                    progress: Progress::default(),
                    preview: None,
                    generation: None,
                });
        }
    }

    /// keeps the armed outputs whose visible workspace the switch actually
    /// changed, and drops the rest
    pub(in crate::shell) fn finish_workspace_switch_intent(
        &mut self,
        step: Option<CycleDirection>,
    ) -> bool {
        let contexts = self.desktop.workspace_contexts();
        self.presentation.pending_workspaces.retain_mut(|intent| {
            let Some(target) = switched_workspace(intent, &contexts) else {
                return false;
            };
            // A switch on another output can share the pending handoff.
            if intent.target != target {
                intent.target = target;
                intent.step = step;
            }
            true
        });
        if self.presentation.pending_workspaces.is_empty() {
            debug!("workspace switch did not animate: no output changed the workspace it shows");
            return false;
        }
        true
    }

    pub(in crate::shell) fn handoff_workspace_switches(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
    ) -> bool {
        let intents = std::mem::take(&mut self.presentation.pending_workspaces);
        let mut changed = false;
        for intent in intents {
            let source = self.workspace_visuals(source_order, intent.source);
            let target = intent.preview.as_ref().map_or_else(
                || self.workspace_visuals(target_order, intent.target),
                |preview| preview.views.clone(),
            );
            let generation = intent.generation.unwrap_or_else(|| self.next_generation());
            let previous = self
                .presentation
                .workspaces
                .iter()
                .find(|transition| transition.output_name() == intent.output_name);
            let transition =
                WorkspaceTransition::new(generation, intent.clone(), source, target, previous);
            self.presentation
                .workspaces
                .retain(|active| active.output_name() != intent.output_name);
            if let Some(transition) = transition {
                self.presentation.workspaces.push(transition);
                changed = true;
            } else {
                debug!(
                    output = intent.output_name,
                    source = intent.source.number(),
                    target = intent.target.number(),
                    "workspace switch did not animate: neither workspace has anything to slide"
                );
            }
        }
        changed
    }

    fn workspace_visuals(
        &self,
        order: &[ViewId],
        workspace: WorkspaceId,
    ) -> Vec<(ViewId, LayoutRect, LayoutRect)> {
        order
            .iter()
            .copied()
            .filter(|id| !self.desktop.is_pinned(*id))
            .filter(|id| self.desktop.workspace_for_view(*id) == Some(workspace.into()))
            .filter_map(|id| {
                let (outer, content) = self.presented_target(id)?;
                Some((id, outer, content))
            })
            .collect()
    }

    pub(crate) fn prepare_workspace_transition_frame(
        &mut self,
        output_name: &str,
        sampled_at: Duration,
    ) -> bool {
        let numbered = self
            .presentation
            .workspaces
            .iter_mut()
            .filter(|transition| transition.output_name() == output_name)
            .any(|transition| transition.prepare(sampled_at));
        let overview = self.prepare_overview_frame(output_name, sampled_at);
        self.prepare_special_workspace_transition_frame(output_name, sampled_at)
            || numbered
            || overview
    }

    pub(crate) fn accept_workspace_transition_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.presentation.workspaces.iter().any(|transition| {
            transition.output_name() == output_name && transition.has_pending_sample()
        });
        let mut returned = false;
        self.presentation.workspaces.retain_mut(|transition| {
            if transition.output_name() != output_name {
                return true;
            }
            let endpoint = transition.accept();
            returned |= endpoint && transition.returning();
            !endpoint
        });
        if returned {
            self.settle_visual_presentation();
            self.finish_resize_transactions();
        }
        let overview = self.accept_overview_frame(output_name);
        self.accept_special_workspace_transition_frame(output_name) || accepted || overview
    }

    pub(crate) fn workspace_transition_owns_output(&self, output_name: &str) -> bool {
        self.presentation
            .overview
            .as_ref()
            .is_some_and(|transition| transition.owns_output(output_name))
            || self.special_workspace_transition_paces_output(output_name)
            || self
                .presentation
                .workspaces
                .iter()
                .any(|transition| transition.output_name() == output_name)
    }

    pub(crate) fn workspace_transition_paces_output(&self, output_name: &str) -> bool {
        self.overview_paces_output(output_name)
            || self.special_workspace_transition_paces_output(output_name)
            || self
                .presentation
                .workspaces
                .iter()
                .any(|transition| transition.output_name() == output_name && transition.paces())
    }

    pub(crate) fn settle_workspace_transitions(&mut self) -> bool {
        self.settle_special_workspace_transition() | self.settle_numbered_workspace_transitions()
    }

    /// drops the armed intents and leaves everything already sliding alone
    pub(in crate::shell) fn discard_workspace_switch_intents(&mut self) {
        self.presentation.pending_workspaces.clear();
    }

    pub(in crate::shell) fn settle_numbered_workspace_transitions(&mut self) -> bool {
        let changed = !self.presentation.workspaces.is_empty()
            || !self.presentation.pending_workspaces.is_empty();
        self.presentation.workspaces.clear();
        self.presentation.pending_workspaces.clear();
        changed
    }

    pub(in crate::shell) fn workspace_visual_geometry(
        &self,
        id: ViewId,
        scene: bool,
    ) -> Option<(LayoutRect, LayoutRect, &str, LayoutRect)> {
        self.special_workspace_transition_geometry(id).or_else(|| {
            self.presentation
                .workspaces
                .iter()
                .find_map(|transition| transition.geometry(id, scene))
        })
    }

    pub(in crate::shell) fn visual_presentation_order(&self) -> Vec<ViewId> {
        let mut ready = self.presentation_order().collect::<Vec<_>>();
        if let Some(transition) = &self.presentation.overview {
            for tile in &transition.grid {
                for id in &tile.views {
                    if !ready.contains(id) && self.desktop.is_shown_in_workspace(*id) {
                        ready.push(*id);
                    }
                }
            }
        }
        let hoisted = if self.presentation.workspaces.is_empty() {
            Vec::new()
        } else {
            ready
                .iter()
                .copied()
                .filter(|id| {
                    self.desktop.is_pinned(*id)
                        || self.desktop.is_scratchpad(*id)
                            && self.presented_output_name(*id).is_some_and(|output| {
                                self.presentation
                                    .workspaces
                                    .iter()
                                    .any(|slide| slide.output_name() == output)
                            })
                })
                .collect::<Vec<_>>()
        };
        self.special_workspace_transition_order()
            .chain(hoisted.iter().copied())
            .chain(
                self.presentation
                    .workspaces
                    .iter()
                    .flat_map(WorkspaceTransition::order),
            )
            .chain(ready.into_iter().filter(|id| {
                !hoisted.contains(id)
                    && !self.special_workspace_transition_contains(*id)
                    && !self
                        .presentation
                        .workspaces
                        .iter()
                        .any(|transition| transition.contains(*id))
            }))
            .collect()
    }

    pub(in crate::shell) fn workspace_transition_damages(&self) -> Vec<SceneDamage> {
        self.presentation
            .workspaces
            .iter()
            .filter_map(WorkspaceTransition::damage)
            .chain(self.special_workspace_transition_damage())
            .collect()
    }
}

/// the workspace an armed output ended up showing, when the switch changed it
fn switched_workspace(
    intent: &WorkspaceSwitchIntent,
    contexts: &[(WorkspaceId, String, LayoutRect)],
) -> Option<WorkspaceId> {
    let (target, _, bounds) = contexts
        .iter()
        .find(|(_, name, _)| *name == intent.output_name)?;
    (*target != intent.source && *bounds == intent.output_bounds).then_some(*target)
}

#[cfg(test)]
mod intent_tests {
    use super::{Progress, WorkspaceSwitchIntent, WorkspaceTransition, switched_workspace};
    use crate::{
        animation::TransitionGeneration,
        desktop::{CycleDirection, OutputDescriptor, OutputIdentity, WorkspaceId},
        layout::LayoutRect,
        shell::ShellState,
    };

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).expect("valid workspace number")
    }

    fn descriptor(name: &str, bounds: LayoutRect) -> OutputDescriptor {
        OutputDescriptor::new(
            OutputIdentity::new(name, "test", "test", name),
            name.to_owned(),
            bounds,
        )
    }

    fn intent(output: &str, source: u8, bounds: LayoutRect) -> WorkspaceSwitchIntent {
        let lua = b"sweets.animations({ enabled = true })";
        let spec = sweets_config::load_source(std::path::Path::new("/test/ws.lua"), lua)
            .expect("valid animation config")
            .animations()
            .workspace_switch();
        WorkspaceSwitchIntent {
            source: workspace(source),
            target: workspace(source),
            output_name: output.to_owned(),
            output_bounds: bounds,
            spec: spec.animation(),
            direction: spec.direction(),
            step: None,
            progress: Progress::default(),
            preview: None,
            generation: None,
        }
    }

    #[test]
    fn a_switch_that_changed_no_workspace_leaves_another_output_sliding() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/ws.lua"),
            b"sweets.animations({ enabled = true, workspace_switch = { duration = 300 } })",
        )
        .expect("valid animation config");
        let mut shell = ShellState::new(&config);
        let left = LayoutRect::new((0, 0), (1_000, 600));
        let right = LayoutRect::new((1_000, 0), (800, 600));
        shell
            .desktop
            .sync_outputs(vec![descriptor("left", left), descriptor("right", right)]);
        let view = shell.desktop.create_view(false).expect("a view id");
        shell.presentation.workspaces.push(
            WorkspaceTransition::new(
                TransitionGeneration::FIRST,
                intent("left", 1, left),
                vec![(view, left, left)],
                Vec::new(),
                None,
            )
            .expect("a slide with something to move"),
        );

        shell.prepare_workspace_switch_intent();
        assert!(!shell.finish_workspace_switch_intent(None));

        assert!(shell.presentation.pending_workspaces.is_empty());
        assert_eq!(
            shell
                .presentation
                .workspaces
                .iter()
                .map(WorkspaceTransition::output_name)
                .collect::<Vec<_>>(),
            vec!["left"],
        );
    }

    #[test]
    fn a_coalesced_numbered_switch_keeps_the_other_outputs_step_direction() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/ws.lua"),
            b"sweets.animations({ enabled = true })",
        )
        .expect("valid animation config");
        let mut shell = ShellState::new(&config);
        shell.desktop.sync_outputs(vec![
            descriptor("left", LayoutRect::new((0, 0), (1_000, 600))),
            descriptor("right", LayoutRect::new((1_000, 0), (800, 600))),
        ]);
        assert!(shell.desktop.select_output_named("left"));
        assert!(shell.desktop.switch_workspace(workspace(10)));

        shell.prepare_workspace_switch_intent();
        assert!(shell.desktop.switch_workspace(workspace(1)));
        assert!(shell.finish_workspace_switch_intent(Some(CycleDirection::Next)));
        shell.prepare_workspace_switch_intent();
        assert!(shell.desktop.select_output_named("right"));
        assert!(shell.desktop.switch_workspace(workspace(3)));
        assert!(shell.finish_workspace_switch_intent(None));

        let directions: Vec<_> = shell
            .presentation
            .pending_workspaces
            .iter()
            .map(|intent| (intent.output_name.as_str(), intent.target, intent.step))
            .collect();
        assert_eq!(
            directions,
            vec![
                ("left", workspace(1), Some(CycleDirection::Next)),
                ("right", workspace(3), None),
            ]
        );
    }

    #[test]
    fn an_armed_output_animates_only_when_its_own_workspace_changed() {
        let bounds = LayoutRect::new((0, 0), (1_000, 600));
        let other = LayoutRect::new((1_000, 0), (800, 600));
        let contexts = vec![
            (workspace(2), "DP-1".to_owned(), bounds),
            (workspace(4), "DP-2".to_owned(), other),
        ];

        // the monitor the action was issued from did not change: a numbered
        // switch resolves to the workspace's own output, so this one is out
        assert_eq!(
            switched_workspace(&intent("DP-1", 2, bounds), &contexts),
            None
        );
        // the output that changed is kept even when another output was selected
        assert_eq!(
            switched_workspace(&intent("DP-2", 3, other), &contexts),
            Some(workspace(4))
        );
        // geometry moving under the workspace is a reconfiguration, not a
        // slide, so the armed output is dropped even though the number differs
        assert_eq!(
            switched_workspace(&intent("DP-2", 3, bounds), &contexts),
            None
        );
        // an output that disappeared between arming and finishing
        assert_eq!(
            switched_workspace(&intent("DP-9", 3, bounds), &contexts),
            None
        );
    }
}
