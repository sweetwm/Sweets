use super::{
    DesktopState, ResizeEdge, ViewId, ViewLifecycle, ViewMode, ViewPresentation, WorkspaceRef,
    scrolling::StripResize,
};
use crate::layout::{self, LayoutRect, MasterPosition, MasterRatio};

mod columns;
mod dwindle;
mod grid;
mod keyboard;
#[cfg(test)]
mod keyboard_tests;
mod orientation;
mod selection;

pub(in crate::desktop) use keyboard::keyboard_weight_pair;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResizeAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResizeDirection {
    Grow,
    Shrink,
}

pub(super) const DEFAULT_STACK_WEIGHT: u32 = 1_000;
const MINIMUM_STACK_WEIGHT: u32 = 100;

pub(crate) struct TiledResize {
    view_id: ViewId,
    workspace: WorkspaceRef,
    edges: ResizeEdge,
    master_position: Option<MasterPosition>,
    start_ratio: MasterRatio,
    split_axis: Option<ResizeAxis>,
    invert_split_delta: bool,
    split_gain: i32,
    split_span: i32,
    stack: Option<StackResize>,
    grid_row: Option<GridRowResize>,
    dwindle: Vec<DwindleSplitResize>,
    strip: Option<StripResize>,
}

#[derive(Clone, Copy)]
enum ViewWeight {
    Stack,
    Grid,
}

struct StackResize {
    neighbor: ViewId,
    start_self: u32,
    start_neighbor: u32,
    total_weight: u32,
    span: i32,
    axis: ResizeAxis,
    invert_delta: bool,
    weight: ViewWeight,
}

struct GridRowResize {
    row: usize,
    neighbor_row: usize,
    start_self: u32,
    start_neighbor: u32,
    total_weight: u32,
    span: i32,
    invert_delta: bool,
}

struct DwindleSplitResize {
    split: usize,
    start_ratio: MasterRatio,
    span: i32,
    axis: ResizeAxis,
    invert_delta: bool,
}

impl TiledResize {
    pub(crate) fn view_id(&self) -> ViewId {
        self.view_id
    }

    pub(crate) fn edges(&self) -> ResizeEdge {
        self.edges
    }
}

impl DesktopState {
    pub(crate) fn begin_tiled_resize(
        &mut self,
        id: ViewId,
        requested: ResizeEdge,
    ) -> Option<TiledResize> {
        let view = self.view(id)?;
        if view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return None;
        }

        let workspace_id = view.workspace;
        let workspace = self.workspace(workspace_id)?;
        let start_ratio = workspace.master_ratio;
        let master_position = workspace.master_position;
        let layout_kind = workspace.layout;
        let gaps = self.gaps_for(workspace);
        if layout_kind == sweets_config::LayoutKind::Monocle {
            return None;
        }
        if layout_kind == sweets_config::LayoutKind::Scrolling {
            let (strip, edges) = self.begin_strip_resize(id, requested)?;
            self.focus(id);
            return Some(TiledResize {
                view_id: id,
                workspace: workspace_id,
                edges,
                master_position: None,
                start_ratio,
                split_axis: None,
                invert_split_delta: false,
                split_gain: 1,
                split_span: 1,
                stack: None,
                grid_row: None,
                dwindle: Vec::new(),
                strip: Some(strip),
            });
        }
        let workspace_bounds = workspace.last_bounds;
        let tiled = self.laid_out_tiles(workspace_id);
        let position = tiled.iter().position(|candidate| *candidate == id)?;
        if tiled.len() < 2 {
            return None;
        }

        let split_axis = ResizeAxis::split(master_position);
        let masters = self.master_area_len(workspace_id, tiled.len());
        let has_split = masters < tiled.len();
        let centered = layout_kind == sweets_config::LayoutKind::Centered
            && workspace_bounds.is_some_and(|bounds| {
                layout::uses_centered_bands(
                    bounds,
                    tiled.len(),
                    master_position,
                    layout::CenteredPolicy::new(
                        workspace.master_count,
                        self.center_when_single_stack,
                    ),
                    gaps,
                )
            });
        let columns = layout_kind == sweets_config::LayoutKind::Columns;
        let grid = layout_kind == sweets_config::LayoutKind::Grid;
        let deck = layout_kind == sweets_config::LayoutKind::Deck;
        let dwindle_layout = layout_kind == sweets_config::LayoutKind::Dwindle;
        let (dwindle, dwindle_edges) = if dwindle_layout {
            self.dwindle_resize(workspace_id, position, tiled.len(), requested)
        } else {
            (Vec::new(), ResizeEdge::new(false, false, false, false))
        };
        let split = if columns || grid || dwindle_layout {
            None
        } else if centered {
            centered_split(position, masters, requested, split_axis)
        } else if has_split && split_axis.requested(requested) {
            let edge_is_low = if position < masters {
                !master_position.master_low()
            } else {
                master_position.master_low()
            };
            Some((edge_is_low, !master_position.master_low()))
        } else {
            None
        };
        let mut edges = split
            .map(|(edge_is_low, _)| split_axis.edge(edge_is_low))
            .unwrap_or_else(|| ResizeEdge::new(false, false, false, false));
        edges.left |= dwindle_edges.left;
        edges.right |= dwindle_edges.right;
        edges.top |= dwindle_edges.top;
        edges.bottom |= dwindle_edges.bottom;
        let (stack, grid_row) = if grid {
            self.grid_resize(&tiled, position, requested)
        } else if columns {
            (
                self.columns_resize(
                    &tiled,
                    position,
                    requested,
                    split_axis,
                    master_position.master_low(),
                ),
                None,
            )
        } else if deck || dwindle_layout {
            (None, None)
        } else if centered && position >= masters {
            (
                self.centered_stack_resize(
                    &tiled,
                    position,
                    masters,
                    requested,
                    split_axis.cross(),
                ),
                None,
            )
        } else {
            (
                self.stack_resize(&tiled, position, masters, requested, split_axis.cross()),
                None,
            )
        };
        if let Some(stack) = &stack {
            let stack_edge = stack.axis.edge(stack.invert_delta);
            edges.left |= stack_edge.left;
            edges.right |= stack_edge.right;
            edges.top |= stack_edge.top;
            edges.bottom |= stack_edge.bottom;
        }
        if let Some(row) = &grid_row {
            let row_edge = ResizeAxis::Vertical.edge(row.invert_delta);
            edges.left |= row_edge.left;
            edges.right |= row_edge.right;
            edges.top |= row_edge.top;
            edges.bottom |= row_edge.bottom;
        }
        if !edges.is_valid() && stack.is_none() && grid_row.is_none() && dwindle.is_empty() {
            return None;
        }

        let split_span = if split.is_none() {
            1
        } else if centered {
            workspace_bounds
                .map(|bounds| {
                    layout::centered_resize_span(bounds, tiled.len(), master_position, gaps)
                })
                .unwrap_or(1)
        } else {
            self.resize_slot(tiled[0])
                .zip(
                    tiled
                        .get(masters)
                        .and_then(|stack| self.resize_slot(*stack)),
                )
                .map(|(master, stack)| {
                    split_axis
                        .extent(master)
                        .saturating_add(split_axis.extent(stack))
                })
                .unwrap_or(1)
                .max(1)
        };
        self.focus(id);
        Some(TiledResize {
            view_id: id,
            workspace: workspace_id,
            edges,
            master_position: (layout_kind != sweets_config::LayoutKind::Grid)
                .then_some(master_position),
            start_ratio,
            split_axis: split.map(|_| split_axis),
            invert_split_delta: split.is_some_and(|(_, invert)| invert),
            split_gain: if centered { 2 } else { 1 },
            split_span,
            stack,
            grid_row,
            dwindle,
            strip: None,
        })
    }

    pub(crate) fn update_tiled_resize(&mut self, grab: &TiledResize, delta: (i32, i32)) -> bool {
        let Some(view) = self.view(grab.view_id) else {
            return false;
        };
        if view.workspace != grab.workspace
            || view.lifecycle != ViewLifecycle::Mapped
            || view.mode != ViewMode::Tiled
            || view.presentation != ViewPresentation::Normal
            || view.minimized
        {
            return false;
        }
        if let Some(strip) = &grab.strip {
            return self.update_strip_resize(grab.view_id, grab.workspace, strip, delta);
        }
        let Some(workspace) = self.workspace(grab.workspace) else {
            return false;
        };
        if grab
            .master_position
            .is_some_and(|position| position != workspace.master_position)
        {
            tracing::debug!(?grab.workspace, "tiled resize ignored after orientation changed");
            return false;
        }

        let next_ratio = grab.split_axis.map(|axis| {
            let delta = axis.delta(delta).saturating_mul(grab.split_gain);
            let delta = if grab.invert_split_delta {
                delta.saturating_neg()
            } else {
                delta
            };
            grab.start_ratio.resized_by(delta, grab.split_span)
        });
        let next_stack = grab
            .stack
            .as_ref()
            .map(|stack| resized_stack_pair(stack, stack.axis.delta(delta)));
        let next_grid_row = grab.grid_row.as_ref().map(|row| {
            resized_weight_pair(
                row.start_self,
                row.start_neighbor,
                row.total_weight,
                row.span,
                delta.1,
                row.invert_delta,
            )
        });
        let next_dwindle = grab
            .dwindle
            .iter()
            .map(|split| {
                let delta = split.axis.delta(delta);
                let delta = if split.invert_delta {
                    delta.saturating_neg()
                } else {
                    delta
                };
                (split.split, split.start_ratio.resized_by(delta, split.span))
            })
            .collect::<Vec<_>>();
        let ratio_changed = next_ratio.is_some_and(|ratio| ratio != workspace.master_ratio);
        let stack_changed = next_stack
            .zip(grab.stack.as_ref())
            .is_some_and(|(weights, stack)| {
                self.view(grab.view_id)
                    .zip(self.view(stack.neighbor))
                    .is_some_and(|(view, neighbor)| {
                        let current = match stack.weight {
                            ViewWeight::Stack => (view.stack_weight, neighbor.stack_weight),
                            ViewWeight::Grid => (view.grid_weight, neighbor.grid_weight),
                        };
                        current != weights
                    })
            });
        let grid_row_changed = next_grid_row.is_some_and(|weights| {
            grab.grid_row.as_ref().is_some_and(|row| {
                self.workspace(grab.workspace).is_some_and(|workspace| {
                    let current = |index: usize| {
                        workspace
                            .grid_row_weights
                            .get(index)
                            .copied()
                            .unwrap_or(DEFAULT_STACK_WEIGHT)
                    };
                    (current(row.row), current(row.neighbor_row)) != weights
                })
            })
        });
        let dwindle_changed = next_dwindle
            .iter()
            .any(|(split, ratio)| self.dwindle_ratio(grab.workspace, *split) != Some(*ratio));
        if !ratio_changed && !stack_changed && !grid_row_changed && !dwindle_changed {
            return false;
        }

        if let Some(ratio) = next_ratio
            && let Some(workspace) = self.workspace_mut(grab.workspace)
        {
            workspace.master_ratio = ratio;
            workspace.master_ratio_overridden = true;
        }
        if let Some((self_weight, neighbor_weight)) = next_stack
            && let Some(stack) = &grab.stack
        {
            let own_group = self.view(grab.view_id).and_then(|view| view.group);
            let neighbor_group = self.view(stack.neighbor).and_then(|view| view.group);
            for view in &mut self.views {
                if view.id == grab.view_id || own_group.is_some() && view.group == own_group {
                    match stack.weight {
                        ViewWeight::Stack => view.stack_weight = self_weight,
                        ViewWeight::Grid => view.grid_weight = self_weight,
                    }
                } else if view.id == stack.neighbor
                    || neighbor_group.is_some() && view.group == neighbor_group
                {
                    match stack.weight {
                        ViewWeight::Stack => view.stack_weight = neighbor_weight,
                        ViewWeight::Grid => view.grid_weight = neighbor_weight,
                    }
                }
            }
        }
        if let Some((self_weight, neighbor_weight)) = next_grid_row
            && let Some(row) = &grab.grid_row
            && let Some(workspace) = self.workspace_mut(grab.workspace)
        {
            let required = row.row.max(row.neighbor_row).saturating_add(1);
            workspace
                .grid_row_weights
                .resize(required, DEFAULT_STACK_WEIGHT);
            workspace.grid_row_weights[row.row] = self_weight;
            workspace.grid_row_weights[row.neighbor_row] = neighbor_weight;
        }
        if dwindle_changed && let Some(workspace) = self.workspace_mut(grab.workspace) {
            for (split, ratio) in next_dwindle {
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
            }
        }
        self.retile_workspace(grab.workspace);
        true
    }

    // Measure the slot that the layout weighted, including any fitted tab reservation.
    fn resize_slot(&self, id: ViewId) -> Option<LayoutRect> {
        let view = self.view(id)?;
        Some(view.tab_reservation.slot_around(view.target?))
    }

    /// a boundary inside the run holding `position`: the master area or the stack
    fn stack_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        masters: usize,
        edges: ResizeEdge,
        axis: ResizeAxis,
    ) -> Option<StackResize> {
        let run = if position < masters {
            0..masters
        } else {
            masters..tiled.len()
        };
        let (neighbor_position, invert_delta) = if axis.low_requested(edges) && position > run.start
        {
            (position - 1, true)
        } else if axis.high_requested(edges) && position + 1 < run.end {
            (position + 1, false)
        } else {
            return None;
        };
        let run = tiled.get(run)?;
        let view = self.view(tiled[position])?;
        let neighbor = self.view(tiled[neighbor_position])?;
        let total_weight = run
            .iter()
            .filter_map(|id| self.view(*id))
            .fold(0_u32, |total, view| total.saturating_add(view.stack_weight))
            .max(1);
        let span = run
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

    fn centered_stack_resize(
        &self,
        tiled: &[ViewId],
        position: usize,
        masters: usize,
        edges: ResizeEdge,
        axis: ResizeAxis,
    ) -> Option<StackResize> {
        if position < masters {
            return None;
        }
        let (neighbor_position, invert_delta) =
            if axis.low_requested(edges) && position >= masters + 2 {
                (position - 2, true)
            } else if axis.high_requested(edges) && position + 2 < tiled.len() {
                (position + 2, false)
            } else {
                return None;
            };
        let parity = (position - masters) % 2;
        let view = self.view(tiled[position])?;
        let neighbor = self.view(tiled[neighbor_position])?;
        let column = tiled
            .iter()
            .enumerate()
            .skip(masters)
            .filter(|(index, _)| (index - masters) % 2 == parity)
            .filter_map(|(_, id)| self.view(*id))
            .collect::<Vec<_>>();
        let total_weight = column
            .iter()
            .fold(0_u32, |total, view| total.saturating_add(view.stack_weight))
            .max(1);
        let span = column
            .iter()
            .filter_map(|view| self.resize_slot(view.id))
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

fn centered_split(
    position: usize,
    masters: usize,
    edges: ResizeEdge,
    axis: ResizeAxis,
) -> Option<(bool, bool)> {
    if position < masters {
        if axis.low_requested(edges) {
            Some((true, true))
        } else if axis.high_requested(edges) {
            Some((false, false))
        } else {
            None
        }
    } else if (position - masters).is_multiple_of(2) {
        axis.low_requested(edges).then_some((true, false))
    } else {
        axis.high_requested(edges).then_some((false, true))
    }
}

fn resized_stack_pair(stack: &StackResize, delta: i32) -> (u32, u32) {
    resized_weight_pair(
        stack.start_self,
        stack.start_neighbor,
        stack.total_weight,
        stack.span,
        delta,
        stack.invert_delta,
    )
}

pub(in crate::desktop) fn resized_weight_pair(
    start_self: u32,
    start_neighbor: u32,
    total_weight: u32,
    span: i32,
    delta: i32,
    invert_delta: bool,
) -> (u32, u32) {
    let delta = if invert_delta {
        delta.saturating_neg()
    } else {
        delta
    };
    let weight_delta = rounded_div(
        i64::from(delta).saturating_mul(i64::from(total_weight)),
        i64::from(span),
    );
    let pair = start_self.saturating_add(start_neighbor);
    let minimum = MINIMUM_STACK_WEIGHT.min(pair / 2);
    let maximum = pair.saturating_sub(minimum);
    let self_weight = i64::from(start_self)
        .saturating_add(weight_delta)
        .clamp(i64::from(minimum), i64::from(maximum));
    let self_weight = u32::try_from(self_weight).unwrap_or(maximum);
    (self_weight, pair.saturating_sub(self_weight))
}

fn rounded_div(numerator: i64, denominator: i64) -> i64 {
    let denominator = denominator.max(1);
    if numerator.is_negative() {
        -((-numerator + denominator / 2) / denominator)
    } else {
        (numerator + denominator / 2) / denominator
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        desktop::{CycleDirection, DesktopState, OutputDescriptor, ResizeEdge, ViewId},
        layout::LayoutRect,
    };

    #[test]
    fn a_tiled_resize_cannot_move_the_old_axis_after_a_work_area_turns() {
        let mut desktop = DesktopState::default();
        desktop.update_workspace_layouts(crate::desktop::WorkspaceLayoutUpdate {
            master_position: Some(sweets_config::MasterPosition::Auto),
            ..Default::default()
        });
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        let stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(stack));
        assert!(desktop.map_view(master));
        let Some(grab) =
            desktop.begin_tiled_resize(master, ResizeEdge::new(false, true, false, false))
        else {
            panic!("the master must have a right resize edge");
        };

        assert!(
            desktop
                .set_output_work_areas(&[("test".into(), LayoutRect::new((220, 0), (780, 800)),)])
        );
        assert!(!desktop.update_tiled_resize(&grab, (100, 0)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((220, 0), (780, 400)))
        );
    }

    #[test]
    fn tiled_pointer_resize_moves_shared_boundaries_without_floating() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let bottom = desktop.create_view(false).unwrap_or(ViewId(0));
        let top = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(bottom));
        assert!(desktop.map_view(top));
        assert!(desktop.map_view(master));

        let grab = desktop.begin_tiled_resize(top, ResizeEdge::new(true, false, false, true));
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert_eq!(grab.edges(), ResizeEdge::new(true, false, false, true));
        assert!(desktop.update_tiled_resize(&grab, (100, 100)));

        assert!(!desktop.is_floating(master));
        assert!(!desktop.is_floating(top));
        assert!(!desktop.is_floating(bottom));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (600, 600)))
        );
        assert_eq!(
            desktop.target(top),
            Some(LayoutRect::new((600, 0), (400, 400)))
        );
        assert_eq!(
            desktop.target(bottom),
            Some(LayoutRect::new((600, 400), (400, 200)))
        );
        assert_eq!(desktop.focused(), Some(top));
    }

    #[test]
    fn tiled_pointer_resize_follows_a_vertical_master_split() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert!(desktop.map_view(left));
        assert!(desktop.map_view(master));
        assert!(desktop.cycle_master_position(CycleDirection::Next));

        let grab = desktop.begin_tiled_resize(left, ResizeEdge::new(false, true, true, false));
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert_eq!(grab.edges(), ResizeEdge::new(false, true, true, false));
        assert!(desktop.update_tiled_resize(&grab, (100, 100)));

        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 400)))
        );
        assert_eq!(
            desktop.target(left),
            Some(LayoutRect::new((0, 400), (600, 200)))
        );
        assert_eq!(
            desktop.target(right),
            Some(LayoutRect::new((600, 400), (400, 200)))
        );
    }

    #[test]
    fn tiled_pointer_resize_inverts_delta_for_a_high_side_master() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(stack));
        assert!(desktop.map_view(master));
        for _ in 0..3 {
            assert!(desktop.cycle_master_position(CycleDirection::Next));
        }

        let grab = desktop.begin_tiled_resize(master, ResizeEdge::new(false, false, true, false));
        assert!(grab.is_some());
        let Some(grab) = grab else {
            return;
        };
        assert_eq!(grab.edges(), ResizeEdge::new(false, false, true, false));
        assert!(desktop.update_tiled_resize(&grab, (0, -100)));

        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 200), (1000, 400)))
        );
        assert_eq!(
            desktop.target(stack),
            Some(LayoutRect::new((0, 0), (1000, 200)))
        );
    }

    #[test]
    fn deck_pointer_resize_moves_only_the_master_divider() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let hidden_stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let visible_stack = desktop.create_view(false).unwrap_or(ViewId(0));
        let master = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(hidden_stack));
        assert!(desktop.map_view(visible_stack));
        assert!(desktop.map_view(master));
        assert!(desktop.set_layout(sweets_config::LayoutKind::Deck));

        assert!(
            desktop
                .begin_tiled_resize(visible_stack, ResizeEdge::new(false, false, false, true),)
                .is_none()
        );
        let grab = desktop.begin_tiled_resize(master, ResizeEdge::new(false, true, false, false));
        let Some(grab) = grab else {
            panic!("deck master divider should start a resize");
        };
        assert_eq!(grab.edges(), ResizeEdge::new(false, true, false, false));
        assert!(desktop.update_tiled_resize(&grab, (100, 0)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (600, 600)))
        );
        assert_eq!(
            desktop.target(visible_stack),
            Some(LayoutRect::new((600, 0), (400, 600)))
        );
        assert_eq!(desktop.target(hidden_stack), desktop.target(visible_stack));

        assert!(desktop.cycle_master_position(CycleDirection::Next));
        let vertical =
            desktop.begin_tiled_resize(master, ResizeEdge::new(false, false, false, true));
        let Some(vertical) = vertical else {
            panic!("top deck master divider should start a vertical resize");
        };
        assert_eq!(vertical.edges(), ResizeEdge::new(false, false, false, true));
        assert!(desktop.update_tiled_resize(&vertical, (0, 60)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 420)))
        );
        assert_eq!(desktop.target(hidden_stack), desktop.target(visible_stack));
    }

    #[test]
    fn dwindle_pointer_resize_tracks_recursive_dividers_after_rotation() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views: [ViewId; 4] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        let master = views[3];
        let second = views[2];
        let third = views[1];
        let last = views[0];
        assert!(desktop.set_layout(sweets_config::LayoutKind::Dwindle));

        let corner = desktop.begin_tiled_resize(third, ResizeEdge::new(true, false, true, false));
        let Some(corner) = corner else {
            panic!("dwindle corner should control both ancestor dividers");
        };
        assert_eq!(corner.edges(), ResizeEdge::new(true, false, true, false));
        assert!(desktop.update_tiled_resize(&corner, (100, 60)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (600, 600)))
        );
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((600, 0), (400, 360)))
        );
        assert_eq!(
            desktop.target(third),
            Some(LayoutRect::new((600, 360), (200, 240)))
        );
        assert_eq!(
            desktop.target(last),
            Some(LayoutRect::new((800, 360), (200, 240)))
        );

        assert!(desktop.cycle_master_position(CycleDirection::Next));
        let high_side =
            desktop.begin_tiled_resize(second, ResizeEdge::new(true, false, false, false));
        let Some(high_side) = high_side else {
            panic!("right-side dwindle divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&high_side, (-100, 0)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 360)))
        );
        assert_eq!(
            desktop.target(second),
            Some(LayoutRect::new((300, 360), (700, 240)))
        );
        assert_eq!(
            desktop.target(third),
            Some(LayoutRect::new((0, 360), (300, 120)))
        );
        assert_eq!(
            desktop.target(last),
            Some(LayoutRect::new((0, 480), (300, 120)))
        );

        let retained = views.map(|view| desktop.target(view));
        assert!(desktop.set_layout(sweets_config::LayoutKind::Tile));
        assert!(desktop.set_layout(sweets_config::LayoutKind::Dwindle));
        assert_eq!(views.map(|view| desktop.target(view)), retained);
    }

    #[test]
    fn dwindle_top_right_corner_resizes_both_recursive_axes() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views: [ViewId; 5] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        assert!(desktop.set_layout(sweets_config::LayoutKind::Dwindle));

        let third = views[2];
        let corner = desktop.begin_tiled_resize(third, ResizeEdge::new(false, true, true, false));
        let Some(corner) = corner else {
            panic!("dwindle top-right corner should control both recursive axes");
        };
        assert_eq!(corner.edges(), ResizeEdge::new(false, true, true, false));
        assert!(desktop.update_tiled_resize(&corner, (100, 60)));
        assert_eq!(
            desktop.target(views[4]),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
        assert_eq!(
            desktop.target(views[3]),
            Some(LayoutRect::new((500, 0), (500, 360)))
        );
        assert_eq!(
            desktop.target(third),
            Some(LayoutRect::new((500, 360), (350, 240)))
        );
        assert_eq!(
            desktop.target(views[1]),
            Some(LayoutRect::new((850, 360), (150, 120)))
        );
        assert_eq!(
            desktop.target(views[0]),
            Some(LayoutRect::new((850, 480), (150, 120)))
        );
    }

    #[test]
    fn columns_pointer_resize_follows_rotated_and_reversed_neighbors() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (900, 600)),
        )]);
        let third = desktop.create_view(false).unwrap_or(ViewId(0));
        let second = desktop.create_view(false).unwrap_or(ViewId(0));
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(third));
        assert!(desktop.map_view(second));
        assert!(desktop.map_view(first));
        assert!(desktop.set_layout(sweets_config::LayoutKind::Columns));

        let horizontal =
            desktop.begin_tiled_resize(first, ResizeEdge::new(false, true, false, false));
        let Some(horizontal) = horizontal else {
            panic!("columns divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&horizontal, (100, 0)));
        assert_eq!(desktop.target(first).map(|target| target.size.0), Some(400));
        assert_eq!(
            desktop.target(second).map(|target| target.size.0),
            Some(200)
        );
        assert_eq!(desktop.target(third).map(|target| target.size.0), Some(300));

        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        let vertical =
            desktop.begin_tiled_resize(first, ResizeEdge::new(false, false, true, false));
        let Some(vertical) = vertical else {
            panic!("reversed columns divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&vertical, (0, -100)));
        assert_eq!(desktop.target(first).map(|target| target.size.1), Some(367));
        assert_eq!(desktop.target(second).map(|target| target.size.1), Some(33));
        assert_eq!(desktop.target(third).map(|target| target.size.1), Some(200));
    }

    #[test]
    fn grid_corner_resize_changes_only_its_row_columns_and_adjacent_rows() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1200, 800)),
        )]);
        let views: [ViewId; 5] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        let top_left = views[4];
        let top_middle = views[3];
        let top_right = views[2];
        let bottom_left = views[1];
        assert!(desktop.set_layout(sweets_config::LayoutKind::Grid));

        let grab = desktop.begin_tiled_resize(top_left, ResizeEdge::new(false, true, false, true));
        let Some(grab) = grab else {
            panic!("grid corner should start a two-axis resize");
        };
        assert_eq!(grab.edges(), ResizeEdge::new(false, true, false, true));
        assert!(desktop.update_tiled_resize(&grab, (100, 100)));

        assert_eq!(
            desktop.target(top_left),
            Some(LayoutRect::new((0, 0), (500, 500)))
        );
        assert_eq!(
            desktop.target(top_middle),
            Some(LayoutRect::new((500, 0), (300, 500)))
        );
        assert_eq!(
            desktop.target(top_right),
            Some(LayoutRect::new((800, 0), (400, 500)))
        );
        assert_eq!(
            desktop.target(bottom_left),
            Some(LayoutRect::new((0, 500), (600, 300)))
        );
    }

    #[test]
    fn centered_pointer_resize_grows_the_master_symmetrically() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views: [ViewId; 4] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        let master = views[3];
        assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));

        let grab = desktop.begin_tiled_resize(master, ResizeEdge::new(false, true, false, false));
        let Some(grab) = grab else {
            panic!("centered master divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&grab, (100, 0)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((150, 0), (700, 600)))
        );
    }

    #[test]
    fn centered_single_stack_pointer_resize_moves_both_master_edges() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views: [ViewId; 2] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));
        assert!(desktop.replace_center_when_single_stack(true));
        let master = views[1];
        let stack = views[0];
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((250, 0), (500, 600)))
        );
        assert_eq!(
            desktop.target(stack),
            Some(LayoutRect::new((750, 0), (250, 600)))
        );
        let grab = desktop.begin_tiled_resize(master, ResizeEdge::new(false, true, false, false));
        let Some(grab) = grab else {
            panic!("centered master divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&grab, (100, 0)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((150, 0), (700, 600)))
        );
        assert_eq!(
            desktop.target(stack),
            Some(LayoutRect::new((850, 0), (150, 600)))
        );
    }

    #[test]
    fn centered_pointer_resize_changes_only_one_side_stack() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views: [ViewId; 4] =
            std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));
        let high_top = views[2];
        let low = views[1];
        let high_bottom = views[0];

        let grab = desktop.begin_tiled_resize(high_top, ResizeEdge::new(false, false, false, true));
        let Some(grab) = grab else {
            panic!("centered side-column divider should start a resize");
        };
        assert!(desktop.update_tiled_resize(&grab, (0, 100)));
        assert_eq!(
            desktop.target(high_top).map(|target| target.size.1),
            Some(400)
        );
        assert_eq!(
            desktop.target(high_bottom).map(|target| target.size.1),
            Some(200)
        );
        assert_eq!(desktop.target(low).map(|target| target.size.1), Some(600));
    }
}
