use super::{DesktopState, ViewId, WorkspaceRecord};
use crate::layout::{self, LayoutGaps, LayoutKind, LayoutRect, MasterPosition, MasterRatio};

/// One workspace's tiled slot geometry, expressed only as layout inputs.
///
/// Slot geometry is a pure function of these inputs, so the same description
/// answers both "where do the workspace's current tiles go" and "where would a
/// tile land if the order gained one member".
pub(super) struct TiledArrangement<'a> {
    pub(super) bounds: LayoutRect,
    pub(super) count: usize,
    pub(super) layout: LayoutKind,
    pub(super) master_ratio: MasterRatio,
    pub(super) master_position: MasterPosition,
    pub(super) gaps: LayoutGaps,
    /// Per-tile stack weights in tiled order, master first.
    pub(super) weights: &'a [u32],
    pub(super) grid_weights: &'a [u32],
    pub(super) grid_row_weights: &'a [u32],
    pub(super) dwindle_ratios: &'a [MasterRatio],
}

impl TiledArrangement<'_> {
    pub(super) fn slots(&self) -> Vec<LayoutRect> {
        let stack_weights = self.weights.get(1..).unwrap_or_default();
        match self.layout {
            LayoutKind::Tile => layout::master_stack_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
                stack_weights,
            ),
            LayoutKind::Monocle => layout::monocle(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
            ),
            LayoutKind::Centered => layout::centered_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
                stack_weights,
            ),
            LayoutKind::Grid => layout::grid_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
                self.grid_weights,
                self.grid_row_weights,
            ),
            LayoutKind::Columns => layout::columns_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
                self.weights,
            ),
            LayoutKind::Deck => layout::deck(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
            ),
            LayoutKind::Dwindle => layout::dwindle_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.gaps,
                self.dwindle_ratios,
            ),
        }
    }
}

/// The per-view weights a workspace's tiled order contributes to its layout.
pub(super) struct TiledWeights {
    pub(super) stack: Vec<u32>,
    pub(super) grid: Vec<u32>,
}

impl DesktopState {
    pub(super) fn tiled_weights(&self, tiled: &[ViewId]) -> TiledWeights {
        TiledWeights {
            stack: tiled
                .iter()
                .filter_map(|id| self.view(*id).map(|view| view.stack_weight))
                .collect(),
            grid: tiled
                .iter()
                .filter_map(|id| self.view(*id).map(|view| view.grid_weight))
                .collect(),
        }
    }

    pub(super) fn arrangement<'a>(
        &self,
        workspace: &'a WorkspaceRecord,
        bounds: LayoutRect,
        count: usize,
        weights: &'a TiledWeights,
    ) -> TiledArrangement<'a> {
        TiledArrangement {
            bounds,
            count,
            layout: workspace.layout,
            master_ratio: workspace.master_ratio,
            master_position: workspace.master_position,
            gaps: self.layout_styles.gaps(workspace.layout, self.gaps),
            weights: &weights.stack,
            grid_weights: &weights.grid,
            grid_row_weights: &workspace.grid_row_weights,
            dwindle_ratios: &workspace.dwindle_ratios,
        }
    }
}
