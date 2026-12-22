use super::{ResizeAxis, StackResize, ViewWeight};
use crate::desktop::{DesktopState, ResizeEdge, ViewId};

impl DesktopState {
    pub(super) fn columns_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        edges: ResizeEdge,
        axis: ResizeAxis,
        low_first: bool,
    ) -> Option<StackResize> {
        let (neighbor_position, invert_delta) = if axis.low_requested(edges) {
            let neighbor = if low_first {
                position.checked_sub(1)
            } else {
                position
                    .checked_add(1)
                    .filter(|neighbor| *neighbor < tiled.len())
            }?;
            (neighbor, true)
        } else if axis.high_requested(edges) {
            let neighbor = if low_first {
                position
                    .checked_add(1)
                    .filter(|neighbor| *neighbor < tiled.len())
            } else {
                position.checked_sub(1)
            }?;
            (neighbor, false)
        } else {
            return None;
        };
        let view = self.view(*tiled.get(position)?)?;
        let neighbor = self.view(*tiled.get(neighbor_position)?)?;
        let total_weight = tiled
            .iter()
            .filter_map(|id| self.view(*id))
            .fold(0_u32, |total, view| total.saturating_add(view.stack_weight))
            .max(1);
        let span = tiled
            .iter()
            .filter_map(|id| self.resize_slot(*id))
            .fold(0_i32, |total, target| {
                total.saturating_add(axis.extent(target))
            })
            .max(1);
        Some(StackResize {
            neighbor: neighbor.id,
            start_self: view.stack_weight,
            start_neighbor: neighbor.stack_weight,
            total_weight,
            span,
            axis,
            invert_delta,
            weight: ViewWeight::Stack,
        })
    }
}
