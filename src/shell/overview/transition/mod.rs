use std::time::Duration;

mod clock;
mod driven;
mod state;
#[cfg(test)]
mod tests;
pub(in crate::shell) use state::OverviewTransition;

use crate::shell::ShellState;

#[derive(Clone, Copy)]
pub(in crate::shell) struct OverviewIntent {
    showing: bool,
    source_open: bool,
    drive: Option<OverviewDrive>,
}

#[derive(Clone, Copy)]
struct OverviewDrive {
    generation: crate::animation::TransitionGeneration,
    position: f64,
}

#[derive(Debug)]
enum OverviewZoomRefusal {
    Disabled,
    NoMotion,
}

impl ShellState {
    pub(in crate::shell) fn queue_overview_rebase(&mut self) {
        if self.presentation.overview.is_some() && self.presentation.pending_overview.is_none() {
            self.presentation.pending_overview = Some(OverviewIntent {
                showing: self.overview_open(),
                source_open: self.presented_overview_is_open(),
                drive: None,
            });
        }
    }

    pub(in crate::shell) fn queue_overview_transition(&mut self, showing: bool) {
        let spec = self.animations.overview();
        if !self.animations.enabled() || !spec.enabled() || spec.duration().is_zero() {
            tracing::debug!(reason = ?OverviewZoomRefusal::Disabled, "overview zoom refused");
            self.settle_overview_transition();
            return;
        }
        let source_open = self.presentation.pending_overview.as_ref().map_or_else(
            || self.presented_overview_is_open(),
            |intent| intent.source_open,
        );
        self.presentation.pending_overview = Some(OverviewIntent {
            showing,
            source_open,
            drive: None,
        });
    }

    pub(in crate::shell) fn handoff_overview_transition(&mut self) {
        let Some(intent) = self.presentation.pending_overview.take() else {
            return;
        };
        let grid = self.overview_grid();
        let outputs = self
            .overview_scales
            .iter()
            .filter_map(|(name, _)| {
                Some((name.clone(), self.desktop.overview_output_bounds(name)?))
            })
            .collect();
        let previous = self.presentation.overview.take();
        let generation = intent
            .drive
            .map_or_else(|| self.next_generation(), |drive| drive.generation);
        let transition = OverviewTransition::new(
            generation,
            self.animations.overview(),
            intent,
            grid,
            outputs,
            previous.as_ref(),
        );
        if transition.completed() {
            tracing::debug!(reason = ?OverviewZoomRefusal::NoMotion, generation = generation.get(), "overview zoom refused");
            self.presentation.overview = None;
        } else {
            tracing::debug!(
                generation = generation.get(),
                showing = intent.showing,
                "overview zoom handed off"
            );
            self.presentation.overview = Some(transition);
        }
    }

    pub(crate) fn settle_overview_transition(&mut self) -> bool {
        let active = self.presentation.overview.take().is_some();
        let pending = self.presentation.pending_overview.take().is_some();
        if active && !self.presentation.holds_configures() {
            self.finish_resize_transactions();
        }
        active || pending
    }

    pub(crate) fn overview_progress(&self, output: &str, scene: bool) -> f32 {
        self.presentation
            .overview
            .as_ref()
            .map_or(1.0, |transition| {
                transition.progress(output, scene && self.overview_camera_can_advance()) as f32
            })
    }

    pub(in crate::shell) fn overview_effect_strength(
        &self,
        output: &str,
        workspace: crate::desktop::WorkspaceId,
        scene: bool,
    ) -> f32 {
        self.presentation
            .overview
            .as_ref()
            .map_or(0.0, |transition| {
                transition.effect_strength(
                    output,
                    workspace,
                    scene && self.overview_camera_can_advance(),
                )
            })
    }

    pub(in crate::shell) fn overview_scene(
        &self,
        purpose: crate::capture::ScenePurpose,
    ) -> Option<super::OverviewPresentation> {
        if let Some(transition) = &self.presentation.overview {
            let mut tiles =
                transition.tiles(!purpose.may_block() && self.overview_camera_can_advance());
            self.project_overview_drag(&mut tiles);
            return Some(tiles);
        }
        self.presented_overview()
    }

    fn overview_camera_can_advance(&self) -> bool {
        !self.presentation.holds_configures() && self.overview_drag.is_none()
    }

    pub(in crate::shell) fn resume_overview_camera_after_move(&mut self) {
        if self.overview_open() && self.presentation.overview.is_some() {
            self.stage_resize_transaction();
        }
    }

    pub(in crate::shell) fn prepare_overview_frame(&mut self, output: &str, at: Duration) -> bool {
        if !self.overview_camera_can_advance() {
            return false;
        }
        self.presentation
            .overview
            .as_mut()
            .is_some_and(|transition| transition.prepare(output, at))
    }

    pub(in crate::shell) fn accept_overview_frame(&mut self, output: &str) -> bool {
        if !self.overview_camera_can_advance() {
            return false;
        }
        let accepted = self
            .presentation
            .overview
            .as_mut()
            .is_some_and(|transition| transition.accept(output));
        if self
            .presentation
            .overview
            .as_ref()
            .is_some_and(OverviewTransition::completed)
        {
            tracing::debug!("overview zoom accepted on every output");
            self.presentation.overview = None;
            self.finish_resize_transactions();
        }
        accepted
    }

    pub(in crate::shell) fn overview_paces_output(&self, output: &str) -> bool {
        self.overview_camera_can_advance()
            && self
                .presentation
                .overview
                .as_ref()
                .is_some_and(|transition| transition.paces(output))
    }
}
