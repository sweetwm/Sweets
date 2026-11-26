//! preparing and controlling the ordinary workspace transition from input

use tracing::debug;

use super::{Progress, WorkspaceSwitchIntent};
use crate::{
    animation::TransitionGeneration,
    desktop::{CycleDirection, ViewId, WorkspaceId},
    layout::LayoutRect,
    shell::ShellState,
};

impl ShellState {
    /// returns a generation token, updates for a retired gesture cannot revive it
    pub(crate) fn begin_driven_workspace(
        &mut self,
        workspace: WorkspaceId,
    ) -> Option<TransitionGeneration> {
        let output = self.desktop.selected_output_name()?.to_owned();
        self.begin_driven_workspace_on(&output, workspace, None)
    }

    pub(crate) fn begin_driven_workspace_on(
        &mut self,
        output_name: &str,
        workspace: WorkspaceId,
        step: Option<CycleDirection>,
    ) -> Option<TransitionGeneration> {
        if self.overview_open() {
            debug!("workspace preview refused: overview owns the presentation");
            return None;
        }
        if self.presentation.is_active()
            || self.resize_transaction_is_queued()
            || self.desktop.move_overlay().is_some()
            || self.tiled_resize.is_some()
            || self.floating_resize.is_some()
        {
            debug!("workspace preview refused: a transaction or grab owns the desktop");
            return None;
        }
        let Some(preview) = self.desktop.preview_workspace_on(output_name, workspace) else {
            debug!("workspace preview refused: destination does not switch this output");
            return None;
        };
        self.settle_visual_presentation();
        self.capture_workspace_switch_presentation();
        let generation = self.next_generation();
        let spec = self.animations.workspace_switch();
        self.presentation
            .pending_workspaces
            .push(WorkspaceSwitchIntent {
                source: preview.source,
                target: preview.target,
                output_name: preview.output_name.clone(),
                output_bounds: preview.bounds,
                spec: spec.animation(),
                direction: spec.direction(),
                step,
                progress: Progress::Driven(0.0),
                preview: Some(preview),
                generation: Some(generation),
            });
        self.stage_resize_transaction();
        self.presentation_redraw = true;
        debug!(?generation, "workspace preview prepared");
        Some(generation)
    }

    pub(crate) fn update_driven_workspace(
        &mut self,
        generation: TransitionGeneration,
        position: f64,
    ) -> bool {
        if !position.is_finite() {
            debug!(
                ?generation,
                "workspace preview update refused: non-finite position"
            );
            return false;
        }
        if let Some(intent) = self
            .presentation
            .pending_workspaces
            .iter_mut()
            .find(|intent| intent.generation == Some(generation))
            && let Progress::Driven(current) = &mut intent.progress
        {
            *current = position.clamp(0.0, 1.0);
            return true;
        }
        let Some(transition) = self
            .presentation
            .workspaces
            .iter_mut()
            .find(|transition| transition.generation() == generation && transition.is_driven())
        else {
            debug!(
                ?generation,
                "workspace preview update ignored: generation retired"
            );
            return false;
        };
        let changed = transition.drive(position);
        self.presentation_redraw |= changed;
        changed
    }

    /// commits through the same policy and fence as a key binding or returns
    /// the current presentation to its unchanged logical source
    pub(crate) fn release_driven_workspace(
        &mut self,
        generation: TransitionGeneration,
        commit: bool,
    ) -> Option<WorkspaceId> {
        let pending = self
            .presentation
            .pending_workspaces
            .iter()
            .find(|intent| intent.generation == Some(generation))
            .map(|intent| (intent.target, intent.output_name.clone()));
        let active = self
            .presentation
            .workspaces
            .iter()
            .find(|transition| transition.generation() == generation && transition.is_driven())
            .map(|transition| (transition.workspace(), transition.output_name().to_owned()));
        let ready = active.is_some();
        let Some((target, output)) = pending.or(active) else {
            debug!(
                ?generation,
                "workspace preview release ignored: generation retired"
            );
            return None;
        };
        let animated = self.window_animations_enabled()
            && self.animations.workspace_switch().enabled()
            && !self.animations.workspace_switch().duration().is_zero();
        if commit {
            // input may have crossed a monitor while the preview was held.
            // Selection changes only now, and the switch still belongs to the
            // output whose geometry was prepared, even for an empty workspace
            if !self.desktop.select_output_named(&output) {
                self.settle_visual_presentation();
                debug!(
                    ?generation,
                    "workspace preview commit refused: output disappeared"
                );
                return None;
            }
            // pending preparation has drawn nothing. ready preview keeps its
            // accepted offsets for the normal handoff to retarget from
            self.presentation
                .pending_workspaces
                .retain(|intent| intent.generation != Some(generation));
            for transition in &mut self.presentation.workspaces {
                if transition.generation() == generation {
                    transition.commit_on_release();
                }
            }
            debug!(?generation, "workspace preview committed");
            return Some(target);
        } else if ready && animated {
            if let Some(transition) = self
                .presentation
                .workspaces
                .iter_mut()
                .find(|transition| transition.generation() == generation)
            {
                transition.return_to_source();
            }
        } else {
            self.settle_visual_presentation();
            self.finish_resize_transactions();
        }
        self.presentation_redraw = true;
        debug!(?generation, commit, "workspace preview released");
        None
    }

    /// prepared neighbour is a transaction destination not logical visibility
    pub(in crate::shell) fn workspace_preview_target(
        &self,
        id: ViewId,
    ) -> Option<(LayoutRect, LayoutRect, &str)> {
        self.presentation
            .pending_workspaces
            .iter()
            .filter_map(|intent| intent.preview.as_ref())
            .find_map(|preview| {
                let (_, outer, content) = preview.views.iter().find(|(view, ..)| *view == id)?;
                Some((*outer, *content, preview.output_name.as_str()))
            })
            .or_else(|| {
                self.presentation
                    .workspaces
                    .iter()
                    .find_map(|transition| transition.preview_target(id))
            })
    }

    pub(crate) fn workspace_is_driven(&self) -> bool {
        self.presentation
            .pending_workspaces
            .iter()
            .any(|intent| intent.preview.is_some())
            || self
                .presentation
                .workspaces
                .iter()
                .any(super::WorkspaceTransition::is_driven)
    }
}
