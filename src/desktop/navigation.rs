use super::{
    DesktopState, OutputId, ViewId, ViewMode, WorkspaceId, WorkspaceRef, scrolling::StripStep,
};
use crate::layout::LayoutRect;
use sweets_config::{FocusWindowMode, RecentWindowsScope};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CycleDirection {
    Next,
    Previous,
}

impl From<sweets_config::CycleDirection> for CycleDirection {
    fn from(direction: sweets_config::CycleDirection) -> Self {
        match direction {
            sweets_config::CycleDirection::Next => Self::Next,
            sweets_config::CycleDirection::Previous => Self::Previous,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Alignment {
    Inline,
    OffAxis,
}

#[derive(Clone, Copy)]
enum NeighborPreference {
    RecentFocus,
    TileOrder,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl From<sweets_config::Direction> for Direction {
    fn from(direction: sweets_config::Direction) -> Self {
        match direction {
            sweets_config::Direction::Left => Self::Left,
            sweets_config::Direction::Right => Self::Right,
            sweets_config::Direction::Up => Self::Up,
            sweets_config::Direction::Down => Self::Down,
        }
    }
}

pub(crate) struct DirectionalMovePlan {
    view: ViewId,
    target: DirectionalMoveTarget,
}

enum DirectionalMoveTarget {
    Reorder {
        workspace: WorkspaceRef,
        edit: TileOrderEdit,
        reveal: bool,
    },
    Output(WorkspaceId, OutputId, Direction),
}

pub(super) enum TileOrderEdit {
    Swap((usize, usize), (usize, usize)),
    Expel((usize, usize), super::ColumnSide),
}

#[derive(Debug)]
pub(crate) enum DirectionalMoveRefusal {
    Edge,
    Ineligible,
}

impl DesktopState {
    pub(crate) fn cycle_focus_excluding(
        &mut self,
        direction: CycleDirection,
        excluded: &[ViewId],
    ) -> bool {
        if self.focused().is_some_and(|id| self.is_covering(id)) {
            return false;
        }
        let focus_order = self
            .focus_order()
            .into_iter()
            .filter(|id| !excluded.contains(id))
            .collect::<Vec<_>>();
        let Some(next) = cycle_target(&focus_order, self.focused(), direction) else {
            return false;
        };
        self.focus_and_reveal(next)
    }

    pub(crate) fn previous_focus_target(
        &self,
        scope: RecentWindowsScope,
        mut allows: impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        let current = self.focused();
        if scope == RecentWindowsScope::Workspace {
            let current = current?;
            if self.is_covering(current) {
                tracing::debug!(?current, "focus_last refused on a covered workspace");
                return None;
            }
        }
        self.recent_views_in(scope)
            .into_iter()
            .find(|&id| Some(id) != current && !self.is_closing(id) && allows(id))
    }

    pub(crate) fn focus_mode_target(
        &self,
        selection: FocusWindowMode,
        excluded: &[ViewId],
    ) -> Option<ViewId> {
        let output = self.selected_output?;
        let selected = self.selected_workspace_id()?;
        let workspace = if selected.is_scratchpad() {
            self.selected_numbered_workspace_id()?.into()
        } else {
            selected
        };
        if self.cover_for_workspace(workspace).is_some()
            || self.scratchpad_cover_on_output(output).is_some()
        {
            tracing::debug!(
                ?workspace,
                "focus by window mode refused on a covered workspace"
            );
            return None;
        }

        let current = self.focused().and_then(|id| self.view(id));
        let mode = match selection {
            FocusWindowMode::Floating => ViewMode::Floating,
            FocusWindowMode::Tiled => ViewMode::Tiled,
            FocusWindowMode::Toggle => match current?.mode {
                ViewMode::Floating => ViewMode::Tiled,
                ViewMode::Tiled => ViewMode::Floating,
            },
        };
        if current.is_some_and(|view| {
            view.mode == mode && view.closing.is_none() && !excluded.contains(&view.id)
        }) {
            return None;
        }

        self.most_recent(self.views.iter().filter_map(|view| {
            (view.mode == mode
                && (view.workspace == workspace
                    || (view.workspace.is_scratchpad()
                        && self.output_id_for_workspace(view.workspace) == Some(output)))
                && self.participates_in_layout(view.id)
                && !excluded.contains(&view.id)
                && self
                    .group_shown(view.id)
                    .is_none_or(|shown| shown == view.id))
            .then_some(view.id)
        }))
    }

    pub(crate) fn focus_local_window(&mut self, id: ViewId) -> bool {
        self.retain_departing_focus();
        self.focus_and_reveal(id)
    }

    /// urgent window that has waited longest, if any
    pub(crate) fn urgent_focus_target(&self) -> Option<ViewId> {
        self.views
            .iter()
            .filter(|view| view.lifecycle == super::ViewLifecycle::Mapped && view.closing.is_none())
            .filter_map(|view| view.urgent.map(|mark| (mark, view.id)))
            .min_by_key(|(mark, _)| *mark)
            .map(|(_, id)| id)
    }

    /// swaps the focused tiled window with the master slot
    pub(crate) fn swap_with_master(&mut self) -> bool {
        let Some(current) = self.focused() else {
            return false;
        };
        if self.is_covering(current) || !self.is_normal_tiled_participant(current) {
            return false;
        }
        let Some(workspace_id) = self.workspace_for_view(current) else {
            return false;
        };
        // strip has no master slot to trade with
        if self.layout_for_view(current) == Some(sweets_config::LayoutKind::Scrolling) {
            return false;
        }
        let Some(target) = self.master_swap_target(workspace_id, current) else {
            return false;
        };
        let projection = self.tiled_projection(workspace_id);
        let (Some(current_span), Some(target_span)) =
            (projection.span_for(current), projection.span_for(target))
        else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(workspace_id) else {
            return false;
        };
        super::order::swap_spans(&mut workspace.tiled_order, current_span, target_span);
        self.retile_workspace(workspace_id);
        true
    }

    /// the window the focused one trades places with: the most recent master
    /// for a stack member, the most recent stack member for a master
    fn master_swap_target(
        &self,
        workspace_id: super::WorkspaceRef,
        current: ViewId,
    ) -> Option<ViewId> {
        let (masters, stack) = self.master_area_split(workspace_id);
        if masters.contains(&current) {
            return self.most_recent(stack.into_iter());
        }
        self.most_recent(masters.into_iter())
    }

    pub(crate) fn replace_focus_direction_only_overlap(&mut self, enabled: bool) {
        self.focus_direction_only_overlap = enabled;
    }

    pub(crate) fn focus_direction(
        &mut self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        focus_cross_monitor: bool,
    ) -> bool {
        let Some(current) = self.focused() else {
            return self
                .selected_workspace_id()
                .map(|workspace| self.laid_out_tiles(workspace))
                .unwrap_or_default()
                .first()
                .copied()
                .is_some_and(|id| self.focus_and_reveal(id))
                || (focus_cross_monitor && self.focus_across_output(direction, geometry));
        };
        if self.is_covering(current) {
            return focus_cross_monitor && self.focus_across_output(direction, geometry);
        }
        match self.strip_focus_step(current, direction) {
            StripStep::Done(next) => return self.focus_and_reveal(next),
            StripStep::End => {
                if focus_cross_monitor && self.focus_across_output(direction, geometry) {
                    return true;
                }
                // wrapping ranks last so it never takes a cross-monitor move
                let wrapped = self.strip_wrap_target(current, direction);
                return wrapped.is_some_and(|next| self.focus_and_reveal(next));
            }
            StripStep::OffStrip => {}
        }
        let neighbor = self.directional_neighbor(
            current,
            direction,
            geometry,
            NeighborPreference::RecentFocus,
        );
        if let Some((next, Alignment::Inline)) = neighbor {
            return self.focus_and_reveal(next);
        }
        if focus_cross_monitor && self.focus_across_output(direction, geometry) {
            return true;
        }
        if self.focus_direction_only_overlap && neighbor.is_some() {
            tracing::debug!(
                ?direction,
                ?current,
                "directional focus refused off-axis fallback"
            );
            return false;
        }
        neighbor.is_some_and(|(next, _)| self.focus_and_reveal(next))
    }

    pub(crate) fn plan_directional_move(
        &self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        move_cross_monitor: bool,
    ) -> Result<DirectionalMovePlan, DirectionalMoveRefusal> {
        use DirectionalMoveRefusal::{Edge, Ineligible};
        use DirectionalMoveTarget::{Output, Reorder};

        let view = self
            .focused()
            .filter(|id| self.is_normal_tiled_participant(*id))
            .ok_or(Ineligible)?;
        let workspace = self.workspace_for_view(view).ok_or(Ineligible)?;
        if self.cover_for_workspace(workspace).is_some()
            || self.scratchpad_cover_obscuring(view).is_some()
        {
            return Err(Ineligible);
        }
        let plan = |target| DirectionalMovePlan { view, target };
        let output = || {
            if !move_cross_monitor {
                return None;
            }
            let output = self.adjacent_output(direction)?;
            let target = self
                .outputs
                .iter()
                .find(|candidate| candidate.id == output)?
                .workspace?;
            (WorkspaceRef::from(target) != workspace && self.workspace_enabled(target))
                .then(|| plan(Output(target, output, direction)))
        };
        match self.plan_strip_move(workspace, view, direction) {
            StripStep::Done(edit) => {
                return Ok(plan(Reorder {
                    workspace,
                    edit,
                    reveal: true,
                }));
            }
            StripStep::End => {
                return output().ok_or(Edge);
            }
            StripStep::OffStrip => {}
        }
        geometry_for(geometry, view).ok_or(Ineligible)?;
        let neighbor =
            self.directional_neighbor(view, direction, geometry, NeighborPreference::TileOrder);
        if !matches!(neighbor, Some((_, Alignment::Inline)))
            && let Some(output) = output()
        {
            return Ok(output);
        }
        let (neighbor, _) = neighbor.ok_or(Edge)?;
        let projection = self.tiled_projection(workspace);
        let edit = TileOrderEdit::Swap(
            projection.span_for(view).ok_or(Ineligible)?,
            projection.span_for(neighbor).ok_or(Ineligible)?,
        );
        Ok(plan(Reorder {
            workspace,
            edit,
            reveal: false,
        }))
    }

    pub(crate) fn apply_directional_move(&mut self, plan: DirectionalMovePlan) -> bool {
        if self.focused() != Some(plan.view) {
            return false;
        }
        let (workspace, edit, reveal) = match plan.target {
            DirectionalMoveTarget::Reorder {
                workspace,
                edit,
                reveal,
            } => (workspace, edit, reveal),
            DirectionalMoveTarget::Output(workspace, output, entering) => {
                return self.move_focused_between_workspaces_entering(
                    workspace.into(),
                    Some(output),
                    Some(entering),
                );
            }
        };
        match edit {
            TileOrderEdit::Swap(from, to) => {
                let Some(record) = self.workspace_mut(workspace) else {
                    return false;
                };
                super::order::swap_spans(&mut record.tiled_order, from, to);
            }
            TileOrderEdit::Expel(span, side) => {
                if !self.expel_from_column(workspace, plan.view, span, side) {
                    return false;
                }
            }
        }
        self.retile_workspace(workspace);
        if reveal {
            self.reveal_view(plan.view);
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn move_focused(
        &mut self,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        move_cross_monitor: bool,
    ) -> bool {
        self.plan_directional_move(direction, geometry, move_cross_monitor)
            .is_ok_and(|plan| self.apply_directional_move(plan))
    }

    pub(crate) fn cycle_master_position(&mut self, direction: CycleDirection) -> bool {
        let Some(workspace) = self
            .selected_workspace_id()
            .and_then(|id| self.workspace_mut(id))
        else {
            return false;
        };
        let workspace_id = workspace.id;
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
            sweets_config::LayoutKind::Scrolling => {
                return self.cycle_strip_direction(workspace_id, direction);
            }
            layout @ (sweets_config::LayoutKind::Monocle | sweets_config::LayoutKind::Grid) => {
                tracing::debug!(?layout, "master position cycle ignored: no orientation");
                return false;
            }
        };
        workspace.master_position_overridden = true;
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

    #[cfg(test)]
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

    /// the nearest candidate in "direction" and whether it is in-line
    pub(super) fn group_neighbor(&self, current: ViewId, direction: Direction) -> Option<ViewId> {
        let geometry = self
            .tiled_projection(self.workspace_for_view(current)?)
            .views()
            .filter_map(|id| Some((id, self.target(id)?)))
            .collect::<Vec<_>>();
        self.directional_neighbor(current, direction, &geometry, NeighborPreference::TileOrder)
            .map(|(id, _)| id)
    }

    fn directional_neighbor(
        &self,
        current: ViewId,
        direction: Direction,
        geometry: &[(ViewId, LayoutRect)],
        preference: NeighborPreference,
    ) -> Option<(ViewId, Alignment)> {
        let current_rect = geometry_for(geometry, current)?;
        let slots = self.tiled_projection(self.workspace_for_view(current)?);
        slots
            .views()
            .filter(|candidate| *candidate != current && self.is_visible(*candidate))
            .filter_map(|candidate| {
                let rect = geometry_for(geometry, candidate)?;
                direction.rank(current_rect, rect).map(|(off_axis, cost)| {
                    let inline = !off_axis;
                    // focus may return to a recent stack member, movement
                    // must not change its destination after focus repair
                    let recency = std::cmp::Reverse(match preference {
                        NeighborPreference::RecentFocus => self.focus_mark(candidate),
                        NeighborPreference::TileOrder => None,
                    });
                    let order = slots
                        .views()
                        .position(|view| view == candidate)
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
    pub(crate) fn workspace_cycle(self) -> CycleDirection {
        match self {
            Self::Left | Self::Up => CycleDirection::Previous,
            Self::Right | Self::Down => CycleDirection::Next,
        }
    }

    /// returns the off-axis flag and distance key for a candidate in this direction
    pub(crate) fn rank(self, current: LayoutRect, candidate: LayoutRect) -> Option<(bool, i64)> {
        let current_center = center(current);
        let candidate_center = center(candidate);
        let along = self.along(current_center, candidate_center);
        if along <= 0 {
            return None;
        }
        let inline = self.cross_overlap(current, candidate);
        let cost = if inline {
            self.leading_edge_gap(current, candidate).max(0)
        } else {
            along.saturating_add(self.cross_distance(current_center, candidate_center))
        };
        Some((!inline, cost))
    }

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
        desktop::{
            DEFAULT_WORKSPACE, DesktopState, ResizeAxis, ResizeDirection, ViewId, WorkspaceId,
        },
        layout::LayoutRect,
    };
    use sweets_config::{FocusWindowMode, LayoutKind, RecentWindowsScope};

    fn focus_last(desktop: &mut DesktopState, excluded: &[ViewId]) -> bool {
        desktop
            .previous_focus_target(RecentWindowsScope::Workspace, |id| !excluded.contains(&id))
            .is_some_and(|id| desktop.focus_local_window(id))
    }

    #[test]
    fn cycling_skips_a_modal_parent_without_trapping_focus_on_its_dialog() {
        let (mut desktop, views) = four_view_desktop();
        let [_, _, parent, dialog] = views;
        assert_eq!(desktop.focused(), Some(dialog));

        assert!(desktop.cycle_focus_excluding(CycleDirection::Next, &[parent]));
        assert_ne!(desktop.focused(), Some(parent));
        assert_ne!(desktop.focused(), Some(dialog));
        assert!(desktop.cycle_focus_excluding(CycleDirection::Previous, &[parent]));
        assert_eq!(desktop.focused(), Some(dialog));
    }

    #[test]
    fn recent_focus_skips_a_modal_parent_to_reach_an_earlier_window() {
        let (mut desktop, views) = four_view_desktop();
        let [earlier, _, parent, dialog] = views;
        assert!(desktop.focus(earlier));
        assert!(desktop.focus(parent));
        assert!(desktop.focus(dialog));

        assert!(focus_last(&mut desktop, &[parent]));
        assert_eq!(desktop.focused(), Some(earlier));
    }

    #[test]
    fn focus_tiled_skips_the_focused_tile_during_its_close_reflow() {
        let (mut desktop, [_, _, previous, closing]) = four_view_desktop();
        assert_eq!(desktop.focused(), Some(closing));
        assert!(desktop.begin_close_reflow(closing));
        assert_eq!(desktop.focused(), Some(closing));
        assert_eq!(
            desktop.focus_mode_target(FocusWindowMode::Tiled, &[]),
            Some(previous)
        );
    }

    #[test]
    fn navigation_uses_layout_order_geometry_and_recent_column_focus() {
        let (mut desktop, views) = four_view_desktop();
        let [oldest, second, third, master] = views;

        assert!(desktop.cycle_focus_excluding(CycleDirection::Next, &[]));
        assert_eq!(desktop.focused(), Some(third));
        assert!(desktop.cycle_focus_excluding(CycleDirection::Previous, &[]));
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
            Some(sweets_config::MasterPosition::Right),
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
        // scrolling gives every window a half-width, full-height column and
        // rotates the strip instead of a master
        assert!(desktop.cycle_layout(CycleDirection::Next));
        assert_eq!(
            desktop.target(master).map(|target| target.size),
            Some((500, 600))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(
            desktop.target(master).map(|target| target.size),
            Some((1000, 300))
        );
        assert!(desktop.cycle_master_position(CycleDirection::Previous));
        assert_eq!(
            desktop.target(master).map(|target| target.size),
            Some((500, 600))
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
    fn overlap_only_focus_refuses_edge_contacts_without_changing_recency() {
        for (direction, location, overlapping) in [
            (Direction::Right, (300, 200), (300, 199)),
            (Direction::Left, (-100, 200), (-100, 199)),
            (Direction::Down, (200, 300), (199, 300)),
            (Direction::Up, (200, -100), (199, -100)),
        ] {
            let (mut desktop, [candidate, _, _, current]) = four_view_desktop();
            let geometry = [
                (current, LayoutRect::new((100, 100), (100, 100))),
                (candidate, LayoutRect::new(location, (100, 100))),
            ];
            assert!(desktop.focus_direction(direction, &geometry, false));
            assert_eq!(desktop.focused(), Some(candidate));
            assert!(desktop.focus(current));
            let recent = desktop.recent_views();
            let mark = desktop.next_focus_mark;
            desktop.replace_focus_direction_only_overlap(true);
            assert!(!desktop.focus_direction(direction, &geometry, false));
            assert_eq!(desktop.focused(), Some(current));
            assert_eq!(desktop.recent_views(), recent);
            assert_eq!(desktop.next_focus_mark, mark);
            let inline = [
                geometry[0],
                (candidate, LayoutRect::new(overlapping, (100, 100))),
            ];
            assert!(desktop.focus_direction(direction, &inline, false));
            assert_eq!(desktop.focused(), Some(candidate));
            assert!(desktop.focus(current));
            desktop.replace_focus_direction_only_overlap(false);
            assert!(desktop.focus_direction(direction, &geometry, false));
            assert_eq!(desktop.focused(), Some(candidate));
        }
    }

    #[test]
    fn overlap_only_focus_keeps_off_axis_movement_and_group_admission() {
        let (mut desktop, views) = four_view_desktop();
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        desktop.replace_focus_direction_only_overlap(true);
        let geometry = target_geometry(&desktop, views);
        assert!(!desktop.focus_direction(Direction::Left, &geometry, false));
        let mut grouped = desktop.clone();
        assert!(grouped.group_join(Direction::Left));
        assert_eq!(grouped.group_members(views[3]).len(), 2);
        assert_eq!(grouped.focused(), Some(views[3]));
        assert!(desktop.move_focused(Direction::Left, &geometry, false));
    }

    #[test]
    fn a_full_width_master_crosses_the_monitor_instead_of_swapping_off_axis() {
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert!(desktop.cycle_master_position(CycleDirection::Next)); // left -> top
        assert_eq!(desktop.focused(), Some(master));
        assert_eq!(desktop.output_name_for_view(master), Some("left"));

        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(master), Some("right"));

        // directional focus takes the same gate
        let (mut desktop, views) = two_output_desktop();
        desktop.replace_focus_direction_only_overlap(true);
        let [_, _, _, master] = views;
        assert!(desktop.cycle_master_position(CycleDirection::Next));
        assert_eq!(desktop.focused(), Some(master));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.focus_direction(Direction::Right, &geometry, true));
        assert_eq!(desktop.selected_output_name(), Some("right"));
    }

    #[test]
    fn moving_a_returned_master_into_the_stack_uses_tile_order_not_focus_history() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            crate::desktop::OutputDescriptor::test("DP-1", LayoutRect::new((0, 0), (1000, 600))),
            crate::desktop::OutputDescriptor::test("DP-2", LayoutRect::new((1000, 0), (1000, 600))),
        ]);
        assert!(desktop.focus_output_named("DP-2"));
        let views = std::array::from_fn(|_| mapped(&mut desktop));
        let [bottom, middle, top, master] = views;
        assert!(desktop.focus(bottom));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Up, &geometry, true));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Left, &geometry, true));
        let promoted = desktop.target(bottom);
        assert_eq!(promoted, Some(LayoutRect::new((1000, 0), (500, 600))));

        // round-trip through the other output restores master, but repairs
        // focus to the old master in the middle of the source stack
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Left, &geometry, true));
        assert_eq!(desktop.output_name_for_view(bottom), Some("DP-1"));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.target(bottom), promoted);

        // focus keeps its recent-window preference. Movement must instead
        // trade with the first stack slot when spatial scores tie
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.focus_direction(Direction::Right, &geometry, true));
        assert_eq!(desktop.focused(), Some(master));
        assert!(desktop.focus(bottom));
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.tiled_order(), vec![top, bottom, master, middle]);
    }

    #[test]
    fn an_in_line_neighbor_still_outranks_the_adjacent_monitor() {
        // default master occupies one side, so its stack overlaps it on
        // the travelled axis and stays in-line: that swap must still win
        let (mut desktop, views) = two_output_desktop();
        let [_, _, _, master] = views;
        assert_eq!(desktop.focused(), Some(master));
        let geometry = target_geometry(&desktop, views);
        assert!(desktop.move_focused(Direction::Right, &geometry, true));
        assert_eq!(desktop.output_name_for_view(master), Some("left"));
    }

    #[test]
    fn a_window_awaiting_geometry_has_no_workspace_edge_move() {
        use super::DirectionalMoveRefusal::{Edge, Ineligible};

        let mut desktop = desktop_with_output();
        let view = mapped(&mut desktop);
        assert!(matches!(
            desktop.plan_directional_move(Direction::Right, &[], true),
            Err(Ineligible)
        ));
        let geometry = [(view, desktop.target(view).expect("mapped tile target"))];
        assert!(matches!(
            desktop.plan_directional_move(Direction::Right, &geometry, true),
            Err(Edge)
        ));
    }

    #[test]
    fn an_off_axis_neighbor_is_used_when_there_is_no_monitor_that_way() {
        // same full-width master, but travelling away from the only seam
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

    /// four views on the left output of a side-by-side pair.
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
    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(DEFAULT_WORKSPACE)
    }

    fn desktop_with_output() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![crate::desktop::OutputDescriptor::test(
            "test",
            LayoutRect::new((0, 0), (1000, 800)),
        )]);
        desktop
    }

    fn mapped(desktop: &mut DesktopState) -> ViewId {
        let id = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(id));
        assert_eq!(desktop.focused(), Some(id));
        id
    }

    /// focuses "id" without asserting that focus changed, so a test may name
    /// the window it wants selected even when it already is
    fn select(desktop: &mut DesktopState, id: ViewId) {
        desktop.focus(id);
        assert_eq!(desktop.focused(), Some(id));
    }

    #[test]
    fn focus_last_toggles_and_skips_entries_the_user_cannot_see() {
        let mut desktop = desktop_with_output();
        let first = mapped(&mut desktop);
        let second = mapped(&mut desktop);
        let third = mapped(&mut desktop);
        assert_eq!(desktop.focused(), Some(third));

        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(second));
        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(third));
        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(second));

        select(&mut desktop, first);
        assert!(desktop.set_minimized(third, true));
        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(second));

        // unmapped entry stops resolving. view IDs are never reused
        select(&mut desktop, first);
        assert!(desktop.unmap_view(second));
        assert!(!focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(first));
    }

    #[test]
    fn focus_last_toggles_back_to_a_focus_still_in_debounce() {
        let mut desktop = desktop_with_output();
        desktop.replace_focus_debounce(std::time::Duration::ZERO);
        let first = mapped(&mut desktop);
        mapped(&mut desktop);
        let recent = mapped(&mut desktop);
        select(&mut desktop, first);
        desktop.replace_focus_debounce(std::time::Duration::from_secs(60));

        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(recent));
        assert!(focus_last(&mut desktop, &[]));
        assert_eq!(desktop.focused(), Some(first));
    }

    #[test]
    fn urgent_target_is_the_oldest_mark_across_workspaces() {
        let mut desktop = desktop_with_output();
        let first = mapped(&mut desktop);
        let second = mapped(&mut desktop);
        assert!(desktop.move_focused_to_workspace(workspace(2), false));
        select(&mut desktop, first);
        let third = mapped(&mut desktop);
        select(&mut desktop, first);

        assert_eq!(desktop.urgent_focus_target(), None);
        assert!(desktop.set_urgent(third));
        assert!(desktop.set_urgent(second));
        assert_eq!(desktop.urgent_focus_target(), Some(third));

        assert!(!desktop.set_urgent(third));
        assert!(!desktop.set_urgent(first));
        assert_eq!(desktop.urgent_focus_target(), Some(third));

        select(&mut desktop, third);
        assert_eq!(desktop.urgent_focus_target(), Some(second));
        assert!(desktop.unmap_view(second));
        assert_eq!(desktop.urgent_focus_target(), None);
    }

    #[test]
    fn swap_with_master_promotes_a_stack_member_and_demotes_the_master() {
        for layout in LayoutKind::ALL {
            let mut desktop = desktop_with_output();
            desktop.set_layout(layout);
            let first = mapped(&mut desktop);
            // lone tile has nothing to trade places with
            assert!(!desktop.swap_with_master());
            if layout == LayoutKind::Scrolling {
                // strip has no master, so the action never reorders it
                mapped(&mut desktop);
                assert!(!desktop.swap_with_master());
                continue;
            }
            let second = mapped(&mut desktop);
            let third = mapped(&mut desktop);
            // new windows enter at the master slot by default
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);

            // focused stack member becomes the master
            select(&mut desktop, first);
            assert!(desktop.swap_with_master());
            assert_eq!(desktop.tiled_order(), vec![first, second, third]);

            assert!(desktop.swap_with_master());
            assert_eq!(desktop.tiled_order(), vec![third, second, first]);

            // floating window has no tiled slot to swap
            select(&mut desktop, second);
            assert!(desktop.set_view_floating(second, true, (200, 100)));
            assert!(!desktop.swap_with_master());
            assert_eq!(desktop.tiled_order(), vec![third, first]);
        }
    }
}
