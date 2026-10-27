use smithay::utils::{Logical, Point};

use super::{OverviewHit, ShellState};

impl ShellState {
    pub(crate) fn set_overview_data_drag(&mut self, active: bool) {
        if self.overview_data_drag != active {
            self.overview_data_drag = active;
            self.overview_edge = Default::default();
        }
    }

    pub(crate) fn overview_data_drag_target(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<OverviewHit> {
        if !self.overview_open()
            || self.presentation.holds_configures()
            || self.presentation.pending_overview.is_some()
            || self.presentation.overview.is_some()
        {
            return None;
        }
        let tile = self.overview_tile_at(point)?;
        if self.overview_edge_paces(&tile.output_name) {
            return None;
        }
        Some(OverviewHit {
            output_name: tile.output_name,
            workspace: tile.workspace,
            view: None,
        })
    }
}
