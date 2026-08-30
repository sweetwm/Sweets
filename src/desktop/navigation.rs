use super::{DesktopState, ViewId};
use crate::layout::LayoutRect;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CycleDirection {
    Next,
    Previous,
}

/// Whether a directional candidate shares the travelled axis with the current
/// window, or only sits off to one side of it.
///
/// A master spans the whole of the axis it does not split, so nothing is ever
/// in-line with a full-width master left or right - only the stack below it,
/// which is off-axis. An off-axis candidate must not outrank the adjacent
/// monitor, or such a master can never leave its own output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Alignment {
    Inline,
    OffAxis,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl DesktopState {
    pub(crate) fn cycle_focus(&mut self, direction: CycleDirection) -> bool {
        if self.focused().is_some_and(|id| self.is_covering(id)) {
            return false;
        }
        let focus_order = self.focus_order();
        let Some(next) = cycle_target(&focus_order, self.focused(), direction) else {
            return false;
        };
        self.focus(next)
    }

    pub(crate) fn focus_direction(
        &mut self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        focus_cross_monitor: bool,
    ) -> bool {
        let Some(current) = self.focused() else {
            return self
                .tiled_order()
                .first()
                .copied()
                .is_some_and(|id| self.focus(id))
                || (focus_cross_monitor && self.focus_across_output(direction, geometry));
        };
        if self.is_covering(current) {
            return focus_cross_monitor && self.focus_across_output(direction, geometry);
        }
        let neighbor = self.directional_neighbor(current, direction, geometry);
        if let Some((next, Alignment::Inline)) = neighbor {
            return self.focus(next);
        }
        if focus_cross_monitor && self.focus_across_output(direction, geometry) {
            return true;
        }
        // No monitor that way: an off-axis window is better than nothing.
        neighbor.is_some_and(|(next, _)| self.focus(next))
    }

    pub(crate) fn move_focused(
        &mut self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        move_cross_monitor: bool,
    ) -> bool {
        let Some(current) = self.focused() else {
            return false;
        };
        if self.is_covering(current)
            || self.is_floating(current)
            || geometry_for(geometry, current).is_none()
        {
            return false;
        }
        let neighbor = self.directional_neighbor(current, direction, geometry);
        if !matches!(neighbor, Some((_, Alignment::Inline)))
            && move_cross_monitor
            && self.move_tiled_focused_across_output(direction)
        {
            return true;
        }
        // No monitor that way: fall back to the off-axis swap.
        let Some((neighbor, _)) = neighbor else {
            return false;
        };
        let Some(workspace_id) = self.workspace_for_view(current) else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        let Some(current_index) = workspace
            .tiled_order
            .iter()
            .position(|view| *view == current)
        else {
            return false;
        };
        let Some(neighbor_index) = workspace
            .tiled_order
            .iter()
            .position(|view| *view == neighbor)
        else {
            return false;
        };
        workspace.tiled_order.swap(current_index, neighbor_index);
        self.retile_workspace(workspace_id);
        true
    }

    pub(crate) fn cycle_master_position(&mut self, direction: CycleDirection) -> bool {
        let Some(workspace) = self
            .selected_workspace_id()
            .and_then(|id| self.workspace_mut(id))
        else {
            return false;
        };
        if matches!(
            workspace.layout,
            sweets_config::LayoutKind::Monocle | sweets_config::LayoutKind::Grid
        ) {
            return false;
        }
        workspace.master_position = match workspace.layout {
            sweets_config::LayoutKind::Tile
            | sweets_config::LayoutKind::Columns
            | sweets_config::LayoutKind::Deck
            | sweets_config::LayoutKind::Dwindle => match direction {
                CycleDirection::Next => workspace.master_position.clockwise(),
                CycleDirection::Previous => workspace.master_position.counterclockwise(),
            },
            sweets_config::LayoutKind::Centered => {
                workspace.master_position.toggle_centered_orientation()
            }
            sweets_config::LayoutKind::Monocle => {
                unreachable!("monocle returned before rotation")
            }
            sweets_config::LayoutKind::Grid => unreachable!("grid returned before rotation"),
        };
        workspace.master_position_overridden = true;
        let workspace_id = workspace.id;
        self.retile_workspace(workspace_id);
        true
    }

    pub(crate) fn set_layout(&mut self, layout: sweets_config::LayoutKind) -> bool {
        let Some(workspace) = self
            .selected_workspace_id()
            .and_then(|id| self.workspace_mut(id))
        else {
            return false;
        };
        if workspace.layout == layout {
            workspace.layout_overridden = true;
            return false;
        }
        workspace.layout = layout;
        workspace.layout_overridden = true;
        let workspace_id = workspace.id;
        self.retile_workspace(workspace_id);
        true
    }

    pub(crate) fn cycle_layout(&mut self, direction: CycleDirection) -> bool {
        let Some(current) = self
            .selected_workspace_id()
            .and_then(|id| self.workspace(id))
            .map(|workspace| workspace.layout)
        else {
            return false;
        };
        let fallback = match direction {
            CycleDirection::Next => self.layout_cycle.first(),
            CycleDirection::Previous => self.layout_cycle.last(),
        };
        let Some(fallback) = fallback.copied() else {
            return false;
        };
        let layout = self
            .layout_cycle
            .iter()
            .position(|layout| *layout == current)
            .and_then(|index| match direction {
                CycleDirection::Next => {
                    self.layout_cycle.get((index + 1) % self.layout_cycle.len())
                }
                CycleDirection::Previous if index == 0 => self.layout_cycle.last(),
                CycleDirection::Previous => self.layout_cycle.get(index - 1),
            })
            .copied()
            .unwrap_or(fallback);
        self.set_layout(layout)
    }

    pub(super) fn tiled_order(&self) -> Vec<ViewId> {
        self.selected_workspace_id()
            .and_then(|id| self.workspace(id))
            .map(|workspace| {
                workspace
                    .tiled_order
                    .iter()
                    .copied()
                    .filter(|id| self.is_focusable(*id))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn focus_order(&self) -> Vec<ViewId> {
        let Some(workspace) = self
            .selected_workspace_id()
            .and_then(|id| self.workspace(id))
        else {
            return Vec::new();
        };
        workspace
            .tiled_order
            .iter()
            .chain(workspace.floating_stack.iter())
            .copied()
            .filter(|id| self.is_focusable(*id))
            .collect()
    }

    /// The nearest candidate in `direction`, and whether it is in-line.
    ///
    /// In-line candidates always outrank off-axis ones, but the caller still
    /// needs to know which it got: an off-axis candidate loses to the adjacent
    /// monitor, and is used only when there is no monitor that way.
    fn directional_neighbor(
        &self,
        current: ViewId,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
    ) -> Option<(ViewId, Alignment)> {
        let current_rect = geometry_for(geometry, current)?;
        let current_center = center(current_rect);
        self.tiled_order()
            .into_iter()
            .filter(|candidate| *candidate != current)
            .filter_map(|candidate| {
                let rect = geometry_for(geometry, candidate)?;
                let candidate_center = center(rect);
                let along = direction.along(current_center, candidate_center);
                (along > 0).then(|| {
                    let inline = direction.cross_overlap(current_rect, rect);
                    let cost = if inline {
                        direction.leading_edge_gap(current_rect, rect).max(0)
                    } else {
                        along.saturating_add(
                            direction.cross_distance(current_center, candidate_center),
                        )
                    };
                    let workspace = self
                        .workspace_for_view(candidate)
                        .and_then(|id| self.workspace(id));
                    let recency = workspace
                        .into_iter()
                        .flat_map(|workspace| workspace.focus_history.iter().rev())
                        .position(|focused| *focused == candidate)
                        .unwrap_or(usize::MAX);
                    let order = workspace
                        .into_iter()
                        .flat_map(|workspace| workspace.tiled_order.iter())
                        .position(|view| *view == candidate)
                        .unwrap_or(usize::MAX);
                    let alignment = if inline {
                        Alignment::Inline
                    } else {
                        Alignment::OffAxis
                    };
                    (
                        (usize::from(!inline), cost, recency, order),
                        candidate,
                        alignment,
                    )
                })
            })
            .min_by_key(|(key, _, _)| *key)
            .map(|(_, candidate, alignment)| (candidate, alignment))
    }
}

impl Direction {
    pub(super) fn along(self, current: (i64, i64), candidate: (i64, i64)) -> i64 {
        match self {
            Self::Left => current.0.saturating_sub(candidate.0),
            Self::Right => candidate.0.saturating_sub(current.0),
            Self::Up => current.1.saturating_sub(candidate.1),
            Self::Down => candidate.1.saturating_sub(current.1),
        }
    }

    pub(super) fn cross_distance(self, current: (i64, i64), candidate: (i64, i64)) -> i64 {
        match self {
            Self::Left | Self::Right => candidate.1.abs_diff(current.1) as i64,
            Self::Up | Self::Down => candidate.0.abs_diff(current.0) as i64,
        }
    }

    pub(super) fn cross_overlap(self, current: LayoutRect, candidate: LayoutRect) -> bool {
        match self {
            Self::Left | Self::Right => {
                candidate.location.1 < current.location.1.saturating_add(current.size.1)
                    && candidate.location.1.saturating_add(candidate.size.1) > current.location.1
            }
            Self::Up | Self::Down => {
                candidate.location.0 < current.location.0.saturating_add(current.size.0)
                    && candidate.location.0.saturating_add(candidate.size.0) > current.location.0
            }
        }
    }

    pub(super) fn leading_edge_gap(self, current: LayoutRect, candidate: LayoutRect) -> i64 {
        match self {
            Self::Left => i64::from(current.location.0).saturating_sub(i64::from(
                candidate.location.0.saturating_add(candidate.size.0),
            )),
            Self::Right => i64::from(candidate.location.0)
                .saturating_sub(i64::from(current.location.0.saturating_add(current.size.0))),
            Self::Up => i64::from(current.location.1).saturating_sub(i64::from(
                candidate.location.1.saturating_add(candidate.size.1),
            )),
            Self::Down => i64::from(candidate.location.1)
                .saturating_sub(i64::from(current.location.1.saturating_add(current.size.1))),
        }
    }
}

fn cycle_target(
    tiled: &[ViewId],
    focused: Option<ViewId>,
    direction: CycleDirection,
) -> Option<ViewId> {
    let current = focused.and_then(|focused| tiled.iter().position(|id| *id == focused));
    let index = match (current, direction) {
        (_, _) if tiled.is_empty() => return None,
        (None, _) => 0,
        (Some(index), CycleDirection::Next) => (index + 1) % tiled.len(),
        (Some(0), CycleDirection::Previous) => tiled.len() - 1,
        (Some(index), CycleDirection::Previous) => index - 1,
    };
    tiled.get(index).copied()
}

fn geometry_for(geometry: &[(ViewId, LayoutRect)], id: ViewId) -> Option<LayoutRect> {
    geometry
        .iter()
        .find_map(|(candidate, rect)| (*candidate == id).then_some(*rect))
}

fn center(rect: LayoutRect) -> (i64, i64) {
    (
        i64::from(rect.location.0)
            .saturating_mul(2)
            .saturating_add(i64::from(rect.size.0)),
        i64::from(rect.location.1)
            .saturating_mul(2)
            .saturating_add(i64::from(rect.size.1)),
    )
}

#[cfg(test)]
mod tests {
    use super::{CycleDirection, Direction};
    use crate::{
        desktop::{DesktopState, ResizeAxis, ResizeDirection, ViewId},
        layout::LayoutRect,
    };

    #[test]
    fn navigation_uses_layout_order_geometry_and_recent_column_focus() {
        let (mut desktop, views) = four_view_desktop();
        let [oldest, second, third, master] = views;

        assert!(desktop.cycle_focus(CycleDirection::Next));
        assert_eq!(desktop.focused(), Some(third));
        assert!(desktop.cycle_focus(CycleDirection::Previous));
        assert_eq!(desktop.focused(), Some(master));

        assert!(desktop.focus(second));
        assert!(desktop.focus(master));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.focus_direction(Direction::Right, &geometry, true));
        assert_eq!(desktop.focused(), Some(second));
        assert!(desktop.focus_direction(Direction::Up, &geometry, true));
        assert_eq!(desktop.focused(), Some(third));

        assert!(desktop.move_focused(Direction::Left, &geometry, true));
        assert_eq!(desktop.focused(), Some(third));
        assert_eq!(
            desktop.target(third),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 200)))
        );
        assert_eq!(
            desktop.target(oldest),
            Some(LayoutRect::new((500, 400), (500, 200)))
        );
    }

    #[test]
    fn focus_repair_is_mru_and_resize_grows_the_focused_side() {
        let (mut desktop, views) = four_view_desktop();
        let [oldest, second, _, master] = views;

        assert!(desktop.focus(oldest));
        assert!(desktop.focus(second));
        assert!(desktop.unmap_view(second));
        assert_eq!(desktop.focused(), Some(oldest));

        assert!(desktop.focus(master));
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (550, 600)))
        );

        assert!(desktop.focus(oldest));
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (500, 600)))
        );
    }

    #[test]
    fn master_position_cycles_clockwise_and_counterclockwise_per_workspace() {
        let (mut desktop, views) = four_view_desktop();
        let master = views[3];

        for expected in [
            LayoutRect::new((0, 0), (1000, 300)),
            LayoutRect::new((500, 0), (500, 600)),
            LayoutRect::new((0, 300), (1000, 300)),
            LayoutRect::new((0, 0), (500, 600)),
        ] {
            assert!(desktop.cycle_master_position(CycleDirection::Next));
            assert_eq!(desktop.target(master), Some(expected));
        }

        for expected in [
            LayoutRect::new((0, 300), (1000, 300)),
            LayoutRect::new((500, 0), (500, 600)),
            LayoutRect::new((0, 0), (1000, 300)),
            LayoutRect::new((0, 0), (500, 600)),
        ] {
            assert!(desktop.cycle_master_position(CycleDirection::Previous));
            assert_eq!(desktop.target(master), Some(expected));
        }
    }

    #[test]
    fn centered_layout_does_not_erase_a_four_way_master_position() {
        let (mut desktop, views) = four_view_desktop();
        let master = views[3];
        assert!(desktop.update_layout_config(
            None,
            None,
            Some(crate::layout::MasterPosition::Right),
            None,
            None,
            None,
        ));

        assert!(desktop.set_layout(sweets_config::LayoutKind::Centered));
        assert!(desktop.set_layout(sweets_config::LayoutKind::Dwindle));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );
    }

    #[test]
    fn layout_and_master_cycles_cover_every_topology() {
        let (mut desktop, views) = four_view_desktop();
        let master = views[3];
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 600)))
        );
        assert!(!desktop.cycle_master_position(CycleDirection::Next));
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((250, 0), (500, 600)))
        );

        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 150), (1000, 300)))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Previous));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((250, 0), (500, 600)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (500, 300)))
        );
        assert!(!desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (500, 300)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (250, 600)))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 150)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
        assert_eq!(desktop.target(views[0]), desktop.target(views[1]));
        assert_eq!(desktop.target(views[1]), desktop.target(views[2]));
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Previous));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
        assert_eq!(
            desktop.target(views[2]),
            Some(LayoutRect::new((500, 300), (500, 300)))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((500, 0), (500, 600)))
        );
        assert_eq!(
            desktop.target(views[2]),
            Some(LayoutRect::new((0, 300), (500, 300)))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Previous));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 300)))
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (1000, 600)))
        );
        assert!(!desktop.cycle_master_position(CycleDirection::Previous));
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 150), (1000, 300)))
        );
        assert!(!desktop.set_layout(sweets_config::LayoutKind::Centered));
    }

    #[test]
    fn configured_layout_cycle_controls_subsequent_actions() {
        let (mut desktop, _) = four_view_desktop();
        assert!(desktop.replace_layout_cycle(&[
            sweets_config::LayoutKind::Deck,
            sweets_config::LayoutKind::Tile,
        ]));

        assert!(desktop.set_layout(sweets_config::LayoutKind::Grid));
        assert!(desktop.cycle_layout(CycleDirection::Previous));
        assert_eq!(
            desktop
                .selected_workspace_id()
                .and_then(|id| desktop.workspace(id))
                .map(|ws| ws.layout),
            Some(sweets_config::LayoutKind::Tile)
        );
        assert!(desktop.cycle_layout(CycleDirection::Previous));
        assert_eq!(
            desktop
                .selected_workspace_id()
                .and_then(|id| desktop.workspace(id))
                .map(|ws| ws.layout),
            Some(sweets_config::LayoutKind::Deck)
        );
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop
                .selected_workspace_id()
                .and_then(|id| desktop.workspace(id))
                .map(|ws| ws.layout),
            Some(sweets_config::LayoutKind::Tile)
        );

        assert!(desktop.replace_layout_cycle(&[sweets_config::LayoutKind::Centered]));
        assert!(desktop.cycle_layout(CycleDirection::Previous));
        assert!(!desktop.cycle_layout(CycleDirection::Previous));
        assert!(!desktop.cycle_layout(CycleDirection::Next));
    }

    #[test]
    fn dwindle_keyboard_resize_changes_the_focused_recursive_split() {
        let (mut desktop, views) = four_view_desktop();
        let master = views[3];
        let remainder = views[2];
        assert!(desktop.set_layout(sweets_config::LayoutKind::Dwindle));

        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (550, 600)))
        );
        assert!(desktop.focus(remainder));
        assert!(desktop.resize_focused(ResizeAxis::Vertical, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (550, 600)))
        );
        assert_eq!(
            desktop.target(remainder),
            Some(LayoutRect::new((550, 0), (450, 330)))
        );
        assert!(desktop.focus(views[0]));
        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(views[0]),
            Some(LayoutRect::new((752, 330), (248, 270)))
        );
    }

    #[test]
    fn reload_updates_only_unmodified_workspace_master_defaults() {
        let (mut desktop, views) = four_view_desktop();
        let master = views[3];

        assert!(desktop.update_default_master_ratio(crate::layout::MasterRatio::new(60)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (600, 600)))
        );

        assert!(desktop.resize_focused(ResizeAxis::Horizontal, ResizeDirection::Grow));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (650, 600)))
        );
        assert!(desktop.update_default_master_ratio(crate::layout::MasterRatio::new(70)));
        assert_eq!(
            desktop.target(master),
            Some(LayoutRect::new((0, 0), (650, 600)))
        );
    }

    #[test]
    fn a_full_width_master_crosses_the_monitor_instead_of_swapping_off_axis() {
        // With the master along the top nothing is in-line with it left or
        // right: only the stack columns below, which are off-axis. Those must
        // not outrank the adjacent monitor, or the master can never leave.
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert!(desktop.cycle_master_position(CycleDirection::Next)); // left -> top
        assert_eq!(desktop.focused(), Some(master));
        assert_eq!(desktop.output_name_for_view(master), Some("left"));

        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(master), Some("right"));

        // Directional focus takes the same gate.
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(desktop.focused(), Some(master));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.focus_direction(Direction::Right, &geometry, true));
        assert_eq!(desktop.selected_output_name(), Some("right"));
    }

    #[test]
    fn an_in_line_neighbor_still_outranks_the_adjacent_monitor() {
        // The default master occupies one side, so its stack overlaps it on
        // the travelled axis and stays in-line: that swap must still win.
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert_eq!(desktop.focused(), Some(master));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(master), Some("left"));
    }

    #[test]
    fn an_off_axis_neighbor_is_used_when_there_is_no_monitor_that_way() {
        // Same full-width master, but travelling away from the only seam.
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert!(desktop.cycle_master_position(CycleDirection::Next)); // left -> top
        assert_eq!(desktop.focused(), Some(master));
        let before = desktop.target(master);
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Left, &geometry, true));
        assert_eq!(desktop.output_name_for_view(master), Some("left"));
        assert_ne!(desktop.target(master), before);
    }

    /// Four views on the left output of a side-by-side pair.
    fn two_output_desktop() -> (DesktopState, [ViewId; 4]) {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            crate::desktop::OutputDescriptor::test("left", LayoutRect::new((0, 0), (1000, 600))),
            crate::desktop::OutputDescriptor::test(
                "right",
                LayoutRect::new((1000, 0), (1000, 600)),
            ),
        ]);
        let views = std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        (desktop, views)
    }

    fn four_view_desktop() -> (DesktopState, [ViewId; 4]) {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 600)),
        )]);
        let views = std::array::from_fn(|_| desktop.create_view(false).unwrap_or(ViewId(0)));
        for view in views {
            assert!(desktop.map_view(view));
        }
        (desktop, views)
    }

    fn target_geometry(desktop: &DesktopState, views: [ViewId; 4]) -> Vec<(ViewId, LayoutRect)> {
        views
            .into_iter()
            .filter_map(|view| desktop.target(view).map(|target| (view, target)))
            .collect()
    }
}
