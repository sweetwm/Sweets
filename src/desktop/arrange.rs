use super::{DesktopState, ViewId, WorkspaceRecord, WorkspaceRef, resize::DEFAULT_STACK_WEIGHT};
use crate::layout::{
    self, CenteredPolicy, LayoutGaps, LayoutKind, LayoutRect, MasterCount, MasterPosition,
    MasterRatio,
};

/// one workspaces tiled slot geometry, expressed only as layout inputs
pub(super) struct TiledArrangement<'a> {
    pub(super) bounds: LayoutRect,
    pub(super) count: usize,
    pub(super) layout: LayoutKind,
    pub(super) master_ratio: MasterRatio,
    pub(super) master_count: MasterCount,
    pub(super) center_when_single_stack: bool,
    pub(super) master_position: MasterPosition,
    pub(super) gaps: LayoutGaps,
    /// per-tile stack weights in tiled order, master first.
    pub(super) weights: &'a [u32],
    pub(super) grid_weights: &'a [u32],
    pub(super) grid_row_weights: &'a [u32],
    pub(super) dwindle_ratios: &'a [MasterRatio],
}

impl TiledArrangement<'_> {
    pub(super) fn slots(&self) -> Vec<LayoutRect> {
        match self.layout {
            LayoutKind::Tile => layout::master_stack_weighted(
                self.bounds,
                self.count,
                self.master_ratio,
                self.master_position,
                self.master_count,
                self.gaps,
                self.weights,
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
                CenteredPolicy::new(self.master_count, self.center_when_single_stack),
                self.gaps,
                self.weights,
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
                self.master_count,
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
            // strip is arranged from its columns and camera, not a count
            LayoutKind::Scrolling => Vec::new(),
        }
    }
}

/// the per-view weights a workspaces tiled order contributes to its layout
pub(super) struct TiledWeights {
    pub(super) stack: Vec<u32>,
    pub(super) grid: Vec<u32>,
}

impl DesktopState {
    fn tiled_weights(&self, tiled: impl Iterator<Item = ViewId>) -> TiledWeights {
        let (stack, grid) = tiled
            .filter_map(|id| {
                self.view(id)
                    .map(|view| (view.stack_weight, view.grid_weight))
            })
            .unzip();
        TiledWeights { stack, grid }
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
            master_count: workspace.master_count,
            center_when_single_stack: self.center_when_single_stack,
            master_position: workspace.master_position,
            gaps: self.gaps_for(workspace),
            weights: &weights.stack,
            grid_weights: &weights.grid,
            grid_row_weights: &workspace.grid_row_weights,
            dwindle_ratios: &workspace.dwindle_ratios,
        }
    }

    /// the slots a workspace's layout gives tiled, in that order
    pub(super) fn tiled_slots(
        &self,
        workspace: WorkspaceRef,
        bounds: LayoutRect,
        tiled: &super::slots::TiledProjection,
    ) -> Vec<LayoutRect> {
        let weights = self.tiled_weights(tiled.views());
        self.workspace(workspace)
            .map(|record| {
                self.arrangement(record, bounds, tiled.len(), &weights)
                    .slots()
            })
            .unwrap_or_default()
    }

    /// the tiled order index a point selects in layout a workspace would have once its order
    /// gains "entering"
    pub(super) fn prospective_index_at(
        &self,
        workspace: WorkspaceRef,
        entering: ViewId,
        point: (f64, f64),
        lowest: usize,
    ) -> Option<usize> {
        let prospect = self.prospect(workspace, entering, None)?;
        if prospect.projection.len() == 0 {
            return None;
        }
        (lowest.min(prospect.projection.len())..=prospect.projection.len())
            .filter_map(|index| {
                Some((
                    distance_squared(self.prospective_slot_in(&prospect, index)?, point),
                    index,
                ))
            })
            .min_by(|(first, _), (second, _)| first.total_cmp(second))
            .map(|(_, index)| prospect.projection.insertion_index(index))
    }

    /// the slot "entering" would take at a raw window-order insertion index
    pub(super) fn prospective_slot(
        &self,
        workspace: WorkspaceRef,
        entering: ViewId,
        index: usize,
        bounds: Option<LayoutRect>,
    ) -> Option<LayoutRect> {
        let prospect = self.prospect(workspace, entering, bounds)?;
        self.prospective_slot_in(&prospect, prospect.projection.index_before(index))
    }

    fn prospect(
        &self,
        workspace: WorkspaceRef,
        entering: ViewId,
        bounds: Option<LayoutRect>,
    ) -> Option<Prospect<'_>> {
        let record = self.workspace(workspace)?;
        // a strip classifies a drop against its shown columns instead
        if record.layout == LayoutKind::Scrolling {
            return None;
        }
        let bounds = record.last_bounds.or(bounds)?;
        let projection = self.project_tiled_order(&record.tiled_order, None, Some(entering));
        Some(Prospect {
            record,
            bounds,
            entering_weights: self.tiled_weights(std::iter::once(entering)),
            others_weights: self.tiled_weights(projection.views()),
            projection,
        })
    }

    fn prospective_slot_in(&self, prospect: &Prospect<'_>, index: usize) -> Option<LayoutRect> {
        let weights = insert_weights(&prospect.others_weights, &prospect.entering_weights, index);
        self.arrangement(
            prospect.record,
            prospect.bounds,
            prospect.projection.len() + 1,
            &weights,
        )
        .slots()
        .get(index)
        .copied()
    }
}

/// a workspace's laid-out views, ready to be asked where one more would go
struct Prospect<'a> {
    record: &'a WorkspaceRecord,
    bounds: LayoutRect,
    projection: super::slots::TiledProjection,
    others_weights: TiledWeights,
    entering_weights: TiledWeights,
}

/// squared distance from a point to a slot, zero while the slot covers it
pub(super) fn distance_squared(slot: LayoutRect, point: (f64, f64)) -> f64 {
    let axis = |coordinate: f64, location: i32, size: i32| {
        let low = f64::from(location);
        let high = low + f64::from(size.max(0));
        (low - coordinate).max(coordinate - high).max(0.0)
    };
    let horizontal = axis(point.0, slot.location.0, slot.size.0);
    let vertical = axis(point.1, slot.location.1, slot.size.1);
    horizontal.mul_add(horizontal, vertical * vertical)
}

fn insert_weights(others: &TiledWeights, entering: &TiledWeights, index: usize) -> TiledWeights {
    let insert = |others: &[u32], entering: &[u32]| {
        let mut weights = others.to_vec();
        weights.insert(
            index.min(weights.len()),
            entering.first().copied().unwrap_or(DEFAULT_STACK_WEIGHT),
        );
        weights
    };
    TiledWeights {
        stack: insert(&others.stack, &entering.stack),
        grid: insert(&others.grid, &entering.grid),
    }
}
