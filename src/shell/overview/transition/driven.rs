use crate::{animation::TransitionGeneration, shell::ShellState};

use super::{OverviewDrive, OverviewIntent};

impl ShellState {
    pub(crate) fn begin_driven_overview(&mut self, showing: bool) -> Option<TransitionGeneration> {
        if showing == self.overview_open()
            || self.presentation.holds_configures()
            || self.desktop.move_overlay().is_some()
            || self.tiled_resize.is_some()
            || self.floating_resize.is_some()
            || self.overview_is_driven()
        {
            tracing::debug!("overview gesture refused while unchanged, held or grabbed");
            return None;
        }
        let source = self.presented_overview();
        self.forget_overview_scroll();
        self.capture_resize_presentation();
        let source_open = self.overview_open();
        if showing {
            self.presentation.overview_style_override = None;
        }
        self.desktop.set_overview_open(showing);
        let generation = self.next_generation();
        self.presentation.pending_overview = Some(OverviewIntent {
            showing,
            source_open,
            drive: Some(OverviewDrive {
                generation,
                position: 0.0,
            }),
            target: None,
            source,
            motion: Default::default(),
            freeze_zoom: false,
        });
        if showing {
            self.clear_settled_overview();
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.deliver_keyboard_focus();
        tracing::debug!(?generation, showing, "overview gesture prepared");
        Some(generation)
    }

    pub(crate) fn update_driven_overview(
        &mut self,
        generation: TransitionGeneration,
        position: f64,
    ) -> bool {
        if !position.is_finite() || self.overview_driven_generation() != Some(generation) {
            return false;
        }
        if let Some(drive) = self
            .presentation
            .pending_overview
            .as_mut()
            .and_then(|intent| intent.drive.as_mut())
        {
            drive.position = position.clamp(0.0, 1.0);
            return true;
        }
        let changed = self
            .presentation
            .overview
            .as_mut()
            .is_some_and(|transition| transition.drive(position));
        self.presentation_redraw |= changed;
        changed
    }

    /// release rebases from accepted cameras rather than the newest unpresented input
    pub(crate) fn release_driven_overview(
        &mut self,
        generation: TransitionGeneration,
        commit: bool,
    ) -> bool {
        if self.overview_driven_generation() != Some(generation) {
            return false;
        }
        self.capture_resize_presentation();
        if !commit {
            let open = !self.overview_open();
            self.desktop.set_overview_open(open);
        }
        self.queue_overview_transition(self.overview_open());
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.deliver_keyboard_focus();
        tracing::debug!(?generation, commit, "overview gesture released");
        true
    }

    pub(crate) fn overview_is_driven(&self) -> bool {
        self.overview_driven_generation().is_some()
    }

    fn overview_driven_generation(&self) -> Option<TransitionGeneration> {
        if let Some(intent) = self.presentation.pending_overview.as_ref() {
            return intent.drive.map(|drive| drive.generation);
        }
        self.presentation
            .overview
            .as_ref()
            .and_then(|transition| transition.driven_generation())
    }
}
