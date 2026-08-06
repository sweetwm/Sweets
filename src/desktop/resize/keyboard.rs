use super::{
    GridRowResize, MINIMUM_STACK_WEIGHT, ResizeAxis, ResizeDirection, StackResize, ViewWeight,
};
use crate::desktop::{DesktopState, ViewId, WorkspaceRef};

const KEYBOARD_STACK_STEP: u32 = 100;

impl DesktopState {
    pub(crate) fn resize_focused(&mut self, axis: ResizeAxis, direction: ResizeDirection) -> bool {
        let Some(focused) = self.focused() else {
            return false;
        };
        if self.is_covering(focused) {
            return false;
        }
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        let tiled = self.tiled_order();
        let Some(position) = tiled.iter().position(|view| *view == focused) else {
            return false;
        };
        if tiled.len() < 2 {
            return false;
        }
        let Some((layout, master_position)) = self
            .workspace(workspace_id)
            .map(|workspace| (workspace.layout, workspace.master_position))
        else {
            return false;
        };
        let split_axis = ResizeAxis::split(master_position);
        let follows_single_axis = axis == split_axis || axis == ResizeAxis::Horizontal;
        let changed = match layout {
            sweets_config::LayoutKind::Tile => {
                // Keep the familiar unshifted resize useful after rotating a
                // two-tile workspace: with no stack boundary, the master split
                // is the only boundary that can be resized.
                let horizontal_single_boundary_fallback =
                    axis == ResizeAxis::Horizontal && tiled.len() == 2;
                if axis == split_axis || horizontal_single_boundary_fallback {
                    self.resize_master_ratio(workspace_id, position == 0, direction)
                } else {
                    self.resize_tile_stack(&tiled, position, axis, direction)
                }
            }
            sweets_config::LayoutKind::Centered => {
                if axis == split_axis {
                    self.resize_master_ratio(workspace_id, position == 0, direction)
                } else {
                    self.resize_centered_stack(&tiled, position, axis, direction)
                }
            }
            sweets_config::LayoutKind::Dwindle => {
                self.resize_dwindle_focused(workspace_id, focused, &tiled, axis, direction)
            }
            sweets_config::LayoutKind::Grid => {
                self.resize_grid_cell(&tiled, position, axis, direction)
            }
            sweets_config::LayoutKind::Columns => {
                follows_single_axis
                    && self.resize_column(
                        &tiled,
                        position,
                        split_axis,
                        master_position.master_low(),
                        direction,
                    )
            }
            sweets_config::LayoutKind::Deck => {
                follows_single_axis
                    && self.resize_master_ratio(workspace_id, position == 0, direction)
            }
            sweets_config::LayoutKind::Monocle => false,
        };
        if changed {
            self.retile_workspace(workspace_id);
        }
        changed
    }

    fn resize_master_ratio(
        &mut self,
        workspace_id: WorkspaceRef,
        focused_master: bool,
        direction: ResizeDirection,
    ) -> bool {
        let grow_focused = direction == ResizeDirection::Grow;
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        if !workspace
            .master_ratio
            .adjust(focused_master == grow_focused)
        {
            return false;
        }
        workspace.master_ratio_overridden = true;
        true
    }

    fn resize_tile_stack(
        &mut self,
        tiled: &[ViewId],
        position: usize,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some(focused) = tiled.get(position).copied() else {
            return false;
        };
        let resize = self
            .stack_resize(tiled, position, axis.edge(false), axis)
            .or_else(|| self.stack_resize(tiled, position, axis.edge(true), axis));
        resize.is_some_and(|resize| self.apply_stack_resize(focused, resize, direction))
    }

    fn resize_centered_stack(
        &mut self,
        tiled: &[ViewId],
        position: usize,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some(focused) = tiled.get(position).copied() else {
            return false;
        };
        let resize = self
            .centered_stack_resize(tiled, position, axis.edge(false), axis)
            .or_else(|| self.centered_stack_resize(tiled, position, axis.edge(true), axis));
        resize.is_some_and(|resize| self.apply_stack_resize(focused, resize, direction))
    }

    fn resize_column(
        &mut self,
        tiled: &[ViewId],
        position: usize,
        axis: ResizeAxis,
        low_first: bool,
        direction: ResizeDirection,
    ) -> bool {
        let Some(focused) = tiled.get(position).copied() else {
            return false;
        };
        let resize = self
            .columns_resize(tiled, position, axis.edge(false), axis, low_first)
            .or_else(|| self.columns_resize(tiled, position, axis.edge(true), axis, low_first));
        resize.is_some_and(|resize| self.apply_stack_resize(focused, resize, direction))
    }

    fn resize_grid_cell(
        &mut self,
        tiled: &[ViewId],
        position: usize,
        axis: ResizeAxis,
        direction: ResizeDirection,
    ) -> bool {
        let Some(focused) = tiled.get(position).copied() else {
            return false;
        };
        let (mut stack, mut row) = self.grid_resize(tiled, position, axis.edge(false));
        if stack.is_none() && row.is_none() {
            (stack, row) = self.grid_resize(tiled, position, axis.edge(true));
        }
        if let Some(stack) = stack {
            self.apply_stack_resize(focused, stack, direction)
        } else if let Some(row) = row {
            self.apply_grid_row_resize(row, direction)
        } else {
            false
        }
    }

    fn apply_stack_resize(
        &mut self,
        focused: ViewId,
        resize: StackResize,
        direction: ResizeDirection,
    ) -> bool {
        let Some((focused_weight, neighbor_weight)) =
            keyboard_weight_pair(resize.start_self, resize.start_neighbor, direction)
        else {
            return false;
        };
        for view in &mut self.views {
            let weight = if view.id == focused {
                Some(focused_weight)
            } else if view.id == resize.neighbor {
                Some(neighbor_weight)
            } else {
                None
            };
            let Some(weight) = weight else {
                continue;
            };
            match resize.weight {
                ViewWeight::Stack => view.stack_weight = weight,
                ViewWeight::Grid => view.grid_weight = weight,
            }
        }
        true
    }

    fn apply_grid_row_resize(&mut self, resize: GridRowResize, direction: ResizeDirection) -> bool {
        let Some((focused_weight, neighbor_weight)) =
            keyboard_weight_pair(resize.start_self, resize.start_neighbor, direction)
        else {
            return false;
        };
        let Some(workspace_id) = self.selected_workspace_id() else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        let required = resize.row.max(resize.neighbor_row).saturating_add(1);
        workspace
            .grid_row_weights
            .resize(required, super::DEFAULT_STACK_WEIGHT);
        workspace.grid_row_weights[resize.row] = focused_weight;
        workspace.grid_row_weights[resize.neighbor_row] = neighbor_weight;
        true
    }
}

fn keyboard_weight_pair(
    focused: u32,
    neighbor: u32,
    direction: ResizeDirection,
) -> Option<(u32, u32)> {
    let (donor, recipient) = match direction {
        ResizeDirection::Grow => (neighbor, focused),
        ResizeDirection::Shrink => (focused, neighbor),
    };
    let transfer = donor
        .saturating_sub(MINIMUM_STACK_WEIGHT)
        .min(KEYBOARD_STACK_STEP);
    if transfer == 0 {
        return None;
    }
    let donor = donor.saturating_sub(transfer);
    let recipient = recipient.checked_add(transfer)?;
    Some(match direction {
        ResizeDirection::Grow => (recipient, donor),
        ResizeDirection::Shrink => (donor, recipient),
    })
}
