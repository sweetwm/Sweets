use std::time::Duration;

mod clock;
mod driven;
mod state;
#[cfg(test)]
mod tests;
mod viewport;
pub(in crate::shell) use state::OverviewTransition;

use crate::shell::ShellState;

#[derive(Clone)]
pub(in crate::shell) struct OverviewIntent {
    showing: bool,
    source_open: bool,
    drive: Option<OverviewDrive>,
    pub(in crate::shell) target: Option<super::OverviewPresentation>,
    source: Option<super::OverviewPresentation>,
    motion: OverviewMotion,
    freeze_zoom: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::shell) enum OverviewMotion {
    #[default]
    Zoom,
    Immediate,
    Viewport {
        direct: bool,
    },
}

impl OverviewMotion {
    fn is_viewport(self) -> bool {
        matches!(self, Self::Viewport { .. })
    }
    fn direct(self) -> bool {
        matches!(self, Self::Immediate | Self::Viewport { direct: true })
    }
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
        if (self.presentation.overview.is_some() || self.overview_scrolling())
            && self.presentation.pending_overview.is_none()
        {
            let source = self.presented_overview();
            let motion = if self.animations.enabled()
                && self.animations.overview().enabled()
                && !self.animations.overview().duration().is_zero()
            {
                OverviewMotion::Zoom
            } else {
                OverviewMotion::Immediate
            };
            self.presentation.pending_overview = Some(OverviewIntent {
                showing: self.overview_open(),
                source_open: self.presented_overview_is_open(),
                drive: None,
                target: None,
                source,
                motion,
                freeze_zoom: false,
            });
        }
    }

    pub(in crate::shell) fn queue_overview_transition(&mut self, showing: bool) {
        let spec = self.animations.overview();
        if !self.animations.enabled() || !spec.enabled() || spec.duration().is_zero() {
            tracing::debug!(reason = ?OverviewZoomRefusal::Disabled, "overview zoom refused");
            self.settle_overview_transition();
            if !showing {
                self.clear_settled_overview();
            }
            return;
        }
        let source = self.presented_overview();
        let source_open = self.presentation.pending_overview.as_ref().map_or_else(
            || self.presented_overview_is_open(),
            |intent| intent.source_open,
        );
        self.presentation.pending_overview = Some(OverviewIntent {
            showing,
            source_open,
            drive: None,
            target: None,
            source,
            motion: Default::default(),
            freeze_zoom: false,
        });
    }

    pub(in crate::shell) fn handoff_overview_transition(&mut self) {
        let grid = self.overview_grid();
        let Some(intent) = self.presentation.pending_overview.take() else {
            return;
        };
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
        let showing = intent.showing;
        let transition = OverviewTransition::new(
            generation,
            self.animations.overview(),
            intent,
            grid,
            outputs,
            previous.as_ref(),
        );
        if transition.completed() {
            if !showing {
                self.clear_settled_overview();
            }
            if self.overview.style() == sweets_config::OverviewStyle::Scrolling
                && self.overview_open()
            {
                self.retain_settled_overview(Some(transition.tiles(false)));
            }
            tracing::debug!(reason = ?OverviewZoomRefusal::NoMotion, generation = generation.get(), "overview zoom refused");
            self.presentation.overview = None;
        } else {
            tracing::debug!(
                generation = generation.get(),
                showing,
                "overview zoom handed off"
            );
            self.presentation.overview = Some(transition);
            self.presentation_redraw = true;
        }
    }

    pub(crate) fn settle_overview_transition(&mut self) -> bool {
        let transition = self.presentation.overview.take();
        if self.overview.style() == sweets_config::OverviewStyle::Scrolling
            && self.overview_open()
            && let Some(transition) = &transition
        {
            self.retain_settled_overview(Some(transition.tiles(false)));
        }
        if !self.overview_open() {
            self.clear_settled_overview();
        }
        let active = transition.is_some();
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
        !self.presentation.holds_configures()
            && (self.overview_drag.is_none()
                || self
                    .presentation
                    .overview
                    .as_ref()
                    .is_some_and(|motion| motion.motion.is_viewport()))
    }

    pub(in crate::shell) fn resume_overview_camera_after_move(&mut self) {
        if self.overview_open()
            && (self.presentation.overview.is_some() || self.overview_scrolling())
        {
            self.stage_resize_transaction();
        }
    }

    pub(in crate::shell) fn prepare_overview_frame(&mut self, output: &str, at: Duration) -> bool {
        self.advance_overview_edge(output, at);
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
        if accepted && self.overview.style() == sweets_config::OverviewStyle::Scrolling {
            let tiles = self
                .presentation
                .overview
                .as_ref()
                .map(|motion| motion.tiles(false));
            self.retain_settled_overview(tiles);
        }
        if self
            .presentation
            .overview
            .as_ref()
            .is_some_and(OverviewTransition::completed)
        {
            tracing::debug!("overview zoom accepted on every output");
            if self.overview.style() == sweets_config::OverviewStyle::Scrolling {
                let tiles = self.overview_open().then(|| {
                    self.presentation
                        .overview
                        .as_ref()
                        .map(|motion| motion.tiles(false))
                        .unwrap_or_default()
                });
                self.retain_settled_overview(tiles);
            }
            if self.overview_drag.is_none()
                || self
                    .presentation
                    .overview
                    .as_ref()
                    .is_none_or(|motion| motion.progress(output, false) >= 1.0)
            {
                self.presentation.overview = None;
            }
            self.finish_resize_transactions();
        }
        accepted
    }

    pub(in crate::shell) fn overview_viewport_is_timed(&self) -> bool {
        self.presentation.pending_overview.as_ref().map_or_else(
            || {
                self.presentation
                    .overview
                    .as_ref()
                    .is_some_and(OverviewTransition::viewport_is_timed)
            },
            |intent| intent.motion.is_viewport() && !intent.motion.direct(),
        )
    }

    pub(in crate::shell) fn overview_paces_output(&self, output: &str) -> bool {
        self.overview_edge_paces(output)
            || self.overview_camera_can_advance()
                && self
                    .presentation
                    .overview
                    .as_ref()
                    .is_some_and(|transition| transition.paces(output))
    }
}
