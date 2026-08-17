use std::time::Duration;

use crate::{
    desktop::{ViewId, WorkspaceId},
    layout::LayoutRect,
};

use super::{ShellState, hit_test::SceneDamage};

mod state;
pub(super) use state::WorkspaceTransition;

#[derive(Clone)]
pub(super) struct WorkspaceSwitchIntent {
    source: WorkspaceId,
    target: WorkspaceId,
    output_name: String,
    output_bounds: LayoutRect,
    spec: sweets_config::AnimationSpec,
    direction: sweets_config::WorkspaceAnimationDirection,
}

impl ShellState {
    pub(super) fn prepare_workspace_switch_intent(&mut self) {
        let spec = self.animations.workspace_switch();
        if !self.animations.enabled()
            || !spec.enabled()
            || spec.duration().is_zero()
            || self.desktop.special_workspace_active()
        {
            self.settle_numbered_workspace_transitions();
            return;
        }
        let Some((source, output_name, output_bounds)) = self.desktop.selected_workspace_context()
        else {
            self.settle_numbered_workspace_transitions();
            return;
        };
        if self
            .pending_workspace_switches
            .iter()
            .any(|intent| intent.output_name == output_name)
        {
            return;
        }
        self.pending_workspace_switches.push(WorkspaceSwitchIntent {
            source,
            target: source,
            output_name,
            output_bounds,
            spec: spec.animation(),
            direction: spec.direction(),
        });
    }

    pub(super) fn finish_workspace_switch_intent(&mut self) -> bool {
        let Some((target, output_name, output_bounds)) = self.desktop.selected_workspace_context()
        else {
            self.settle_numbered_workspace_transitions();
            return false;
        };
        let Some(intent) = self
            .pending_workspace_switches
            .iter_mut()
            .find(|intent| intent.output_name == output_name)
        else {
            self.settle_numbered_workspace_transitions();
            return false;
        };
        if intent.source == target || intent.output_bounds != output_bounds {
            self.settle_numbered_workspace_transitions();
            return false;
        }
        intent.target = target;
        true
    }

    pub(super) fn handoff_workspace_switches(
        &mut self,
        source_order: &[ViewId],
        target_order: &[ViewId],
    ) -> bool {
        let intents = std::mem::take(&mut self.pending_workspace_switches);
        let mut changed = false;
        for intent in intents {
            let source = self.workspace_visuals(source_order, intent.source);
            let target = self.workspace_visuals(target_order, intent.target);
            let previous = self
                .workspace_transitions
                .iter()
                .find(|transition| transition.output_name() == intent.output_name);
            let generation = self.next_workspace_generation;
            self.next_workspace_generation = self.next_workspace_generation.next();
            let transition =
                WorkspaceTransition::new(generation, intent.clone(), source, target, previous);
            self.workspace_transitions
                .retain(|active| active.output_name() != intent.output_name);
            if let Some(transition) = transition {
                self.workspace_transitions.push(transition);
                changed = true;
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
            .workspace_transitions
            .iter_mut()
            .filter(|transition| transition.output_name() == output_name)
            .any(|transition| transition.prepare(sampled_at));
        self.prepare_special_workspace_transition_frame(output_name, sampled_at) || numbered
    }

    pub(crate) fn accept_workspace_transition_frame(&mut self, output_name: &str) -> bool {
        let accepted = self.workspace_transitions.iter().any(|transition| {
            transition.output_name() == output_name && transition.has_pending_sample()
        });
        self.workspace_transitions.retain_mut(|transition| {
            transition.output_name() != output_name || !transition.accept()
        });
        self.accept_special_workspace_transition_frame(output_name) || accepted
    }

    pub(crate) fn workspace_transition_paces_output(&self, output_name: &str) -> bool {
        self.special_workspace_transition_paces_output(output_name)
            || self
                .workspace_transitions
                .iter()
                .any(|transition| transition.output_name() == output_name)
    }

    pub(crate) fn settle_workspace_transitions(&mut self) -> bool {
        self.settle_special_workspace_transition() | self.settle_numbered_workspace_transitions()
    }

    pub(super) fn settle_numbered_workspace_transitions(&mut self) -> bool {
        let changed =
            !self.workspace_transitions.is_empty() || !self.pending_workspace_switches.is_empty();
        self.workspace_transitions.clear();
        self.pending_workspace_switches.clear();
        changed
    }

    pub(super) fn workspace_visual_geometry(
        &self,
        id: ViewId,
        scene: bool,
    ) -> Option<(LayoutRect, LayoutRect, &str, LayoutRect)> {
        self.special_workspace_transition_geometry(id).or_else(|| {
            self.workspace_transitions
                .iter()
                .find_map(|transition| transition.geometry(id, scene))
        })
    }

    pub(super) fn visual_presentation_order(&self) -> Vec<ViewId> {
        let ready = self.presentation_order().collect::<Vec<_>>();
        self.special_workspace_transition_order()
            .chain(
                self.workspace_transitions
                    .iter()
                    .flat_map(WorkspaceTransition::order),
            )
            .chain(ready.into_iter().filter(|id| {
                !self.special_workspace_transition_contains(*id)
                    && !self
                        .workspace_transitions
                        .iter()
                        .any(|transition| transition.contains(*id))
            }))
            .collect()
    }

    pub(super) fn workspace_transition_damages(&self) -> Vec<SceneDamage> {
        self.workspace_transitions
            .iter()
            .filter_map(WorkspaceTransition::damage)
            .chain(self.special_workspace_transition_damage())
            .collect()
    }
}
