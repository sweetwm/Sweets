use super::{OverviewIntent, OverviewMotion};
use crate::shell::ShellState;

impl ShellState {
    pub(in crate::shell) fn queue_overview_config_rebase(&mut self) {
        self.queue_overview_rebase();
        if let Some(intent) = &mut self.presentation.pending_overview {
            intent.motion = OverviewMotion::Immediate;
        }
    }

    pub(crate) fn rebase_overview_for_reload(&mut self) -> bool {
        if self.overview_style() != sweets_config::OverviewStyle::Scrolling {
            return self.settle_overview_transition();
        }
        let active =
            self.presentation.overview.is_some() || self.presentation.pending_overview.is_some();
        if active {
            self.capture_resize_presentation();
            self.stage_resize_transaction();
            self.presentation_redraw = true;
        }
        active
    }

    pub(in crate::shell) fn queue_overview_viewport(
        &mut self,
        target: crate::shell::overview::OverviewPresentation,
        direct: bool,
    ) {
        let source = self.presented_overview();
        let freeze_zoom = self.overview_drag.is_some();
        self.capture_resize_presentation();
        let direct = direct
            || !self.animations.enabled()
            || !self.animations.overview().enabled()
            || self.animations.overview().duration().is_zero();
        self.presentation.pending_overview = Some(OverviewIntent {
            showing: true,
            source_open: true,
            drive: None,
            target: Some(target),
            source,
            motion: OverviewMotion::Viewport { direct },
            freeze_zoom,
        });
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.presentation_redraw = true;
    }

    pub(in crate::shell) fn set_overview_source(
        &mut self,
        source: Option<crate::shell::overview::OverviewPresentation>,
    ) {
        if let Some(intent) = &mut self.presentation.pending_overview {
            intent.source = source;
        }
    }
}
