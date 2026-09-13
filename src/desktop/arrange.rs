use super::{DesktopState, ViewId, WorkspaceRecord, WorkspaceRef, resize::DEFAULT_STACK_WEIGHT};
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
    pub(super) scrolling: sweets_config::ScrollingConfig,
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
            // A prospective arrangement has no camera: every tile its own
            // column, seen from the strip's start
            LayoutKind::Scrolling => layout::Strip::new(
                self.bounds,
                self.gaps,
                &vec![
                    layout::StripColumn {
                        members: 1,
                        width: self.scrolling.column_width(),
                    };
                    self.count
                ],
                self.scrolling,
            )
            .map(|strip| strip.slots(strip.place(0)))
            .unwrap_or_default(),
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
            scrolling: self.scrolling,
        }
    }

    /// The tiled-order index a point selects in the layout a workspace would
    /// have once its order gains `entering`.
    ///
    /// A workspace's current slots describe the topology the insertion is about
    /// to replace - one window there covers the whole work area, so every point
    /// is inside it. Each candidate index is arranged with the entering view's
    /// own weights in place instead, and the index whose own slot covers the
    /// point wins. A point in a gap or outside the work area takes the nearest
    /// slot, which is why this always answers when the workspace has bounds.
    ///
    /// `lowest` is the first index the caller will accept, which is how a
    /// directional entry declines to displace a resident master; a drop names
    /// its own position and passes zero.
    ///
    /// `None` means the workspace has no geometry or no other tile, and the
    /// caller decides what an empty destination means.
    pub(super) fn prospective_index_at(
        &self,
        workspace: WorkspaceRef,
        entering: ViewId,
        point: (f64, f64),
        lowest: usize,
    ) -> Option<usize> {
        let record = self.workspace(workspace)?;
        let bounds = record.last_bounds?;
        let others = record
            .tiled_order
            .iter()
            .copied()
            .filter(|id| *id != entering && self.participates_in_tiled_layout(*id))
            .collect::<Vec<_>>();
        if others.is_empty() {
            return None;
        }
        let entering_weights = self.tiled_weights(std::slice::from_ref(&entering));
        let others_weights = self.tiled_weights(&others);
        (lowest.min(others.len())..=others.len())
            .filter_map(|index| {
                let weights = insert_weights(&others_weights, &entering_weights, index);
                let slots = self
                    .arrangement(record, bounds, others.len() + 1, &weights)
                    .slots();
                Some((distance_squared(*slots.get(index)?, point), index))
            })
            .min_by(|(first, _), (second, _)| first.total_cmp(second))
            .map(|(_, index)| index)
    }
}

/// Squared distance from a point to a slot; zero while the slot covers it.
fn distance_squared(slot: LayoutRect, point: (f64, f64)) -> f64 {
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
