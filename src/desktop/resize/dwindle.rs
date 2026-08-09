use super::{DwindleSplitResize, ResizeAxis, ResizeDirection};
use crate::{
    desktop::{DesktopState, ResizeEdge, ViewId, WorkspaceRef},
    layout::{self, MasterPosition, MasterRatio},
};

impl DesktopState {
    pub(crate) fn resize_dwindle_focused(
        &mut self,
        workspace_id: WorkspaceRef,
        focused: ViewId,
        tiled: &[ViewId],
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some(position) = tiled.iter().position(|view| *view == focused) else {
            return false;
        };
        let split_count = tiled.len().saturating_sub(1);
        if split_count == 0 {
            return false;
        }
        let Some(master_position) = self
            .workspace(workspace_id)
            .map(|workspace| workspace.master_position)
        else {
            return false;
        };
        let own_split = (position < split_count)
            .then_some(position)
            .filter(|split| {
                ResizeAxis::split(layout::dwindle_split_side(master_position, *split)) == axis
            });
        let target = own_split.map(|split| (split, true)).or_else(|| {
            (0..position).rev().find_map(|split| {
                (ResizeAxis::split(layout::dwindle_split_side(master_position, split)) == axis)
                    .then_some((split, false))
            })
        });
        let Some((split, focused_is_near)) = target else {
            return false;
        };
        let Some(mut ratio) = self.dwindle_ratio(workspace_id, split) else {
            return false;
        };
        let grow_focused = direction == ResizeDirection::Grow;
        if !ratio.adjust(focused_is_near == grow_focused) {
            return false;
        }
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        if split == 0 {
            workspace.master_ratio = ratio;
            workspace.master_ratio_overridden = true;
        } else {
            if workspace.dwindle_ratios.len() < split {
                workspace
                    .dwindle_ratios
                    .resize(split, MasterRatio::default());
            }
            workspace.dwindle_ratios[split - 1] = ratio;
        }
        true
    }

    pub(super) fn dwindle_resize(
        &self,
        workspace_id: WorkspaceRef,
        position: usize,
        view_count: usize,
        requested: ResizeEdge,
    ) -> (Vec<DwindleSplitResize>, ResizeEdge) {
        let Some(workspace) = self.workspace(workspace_id) else {
            return empty_resize();
        };
        let Some(bounds) = workspace.last_bounds else {
            return empty_resize();
        };
        let gaps = self.layout_styles.gaps(workspace.layout, self.gaps);
        let mut splits = Vec::with_capacity(2);
        let mut edges = ResizeEdge::new(false, false, false, false);
        for (selected, axis, edge_low) in [
            (requested.left, ResizeAxis::Horizontal, true),
            (requested.right, ResizeAxis::Horizontal, false),
            (requested.top, ResizeAxis::Vertical, true),
            (requested.bottom, ResizeAxis::Vertical, false),
        ] {
            if !selected {
                continue;
            }
            let Some(split) = split_for_edge(
                position,
                view_count,
                workspace.master_position,
                axis,
                edge_low,
            ) else {
                continue;
            };
            if splits
                .iter()
                .any(|candidate: &DwindleSplitResize| candidate.split == split)
            {
                continue;
            }
            let Some(start_ratio) = self.dwindle_ratio(workspace_id, split) else {
                continue;
            };
            let Some(span) = layout::dwindle_split_span(
                bounds,
                view_count,
                workspace.master_ratio,
                workspace.master_position,
                gaps,
                &workspace.dwindle_ratios,
                split,
            ) else {
                continue;
            };
            let side = layout::dwindle_split_side(workspace.master_position, split);
            splits.push(DwindleSplitResize {
                split,
                start_ratio,
                span,
                axis,
                invert_delta: !side.master_low(),
            });
            let edge = axis.edge(edge_low);
            edges.left |= edge.left;
            edges.right |= edge.right;
            edges.top |= edge.top;
            edges.bottom |= edge.bottom;
        }
        (splits, edges)
    }

    pub(super) fn dwindle_ratio(
        &self,
        workspace_id: WorkspaceRef,
        split: usize,
    ) -> Option<MasterRatio> {
        let workspace = self.workspace(workspace_id)?;
        if split == 0 {
            Some(workspace.master_ratio)
        } else {
            Some(
                workspace
                    .dwindle_ratios
                    .get(split - 1)
                    .copied()
                    .unwrap_or_default(),
            )
        }
    }
}

fn split_for_edge(
    position: usize,
    view_count: usize,
    master_position: MasterPosition,
    axis: ResizeAxis,
    edge_low: bool,
) -> Option<usize> {
    let split_count = view_count.saturating_sub(1);
    if position >= view_count {
        return None;
    }
    if position < split_count {
        let side = layout::dwindle_split_side(master_position, position);
        if ResizeAxis::split(side) == axis && edge_low != side.master_low() {
            return Some(position);
        }
    }
    (0..position).rev().find(|split| {
        let side = layout::dwindle_split_side(master_position, *split);
        ResizeAxis::split(side) == axis && edge_low == side.master_low()
    })
}

fn empty_resize() -> (Vec<DwindleSplitResize>, ResizeEdge) {
    (Vec::new(), ResizeEdge::new(false, false, false, false))
}
