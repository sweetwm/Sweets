//! focus and movement over a strips columns

use sweets_config::ColumnTarget;
use tracing::debug;

use super::ColumnRun;
use crate::desktop::{DesktopState, Direction, ViewId, WorkspaceRef, order};
use crate::layout::{LayoutKind, LayoutRect, StripAxes};

/// which way a column action works along the strip. "Left" is toward the
/// strip's first column whichever way the strip grows on screen
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ColumnSide {
    Left,
    Right,
}

/// where a screen direction points on a strip
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StripHeading {
    Along(ColumnSide),
    /// within the column, toward its later members when true
    Across {
        after: bool,
    },
}

impl StripHeading {
    fn of(axes: StripAxes, direction: Direction) -> Self {
        let (horizontal, low) = match direction {
            Direction::Left => (true, true),
            Direction::Right => (true, false),
            Direction::Up => (false, true),
            Direction::Down => (false, false),
        };
        if horizontal != axes.horizontal() {
            return Self::Across { after: !low };
        }
        if low == axes.reversed() {
            Self::Along(ColumnSide::Right)
        } else {
            Self::Along(ColumnSide::Left)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ColumnMove {
    Step(ColumnSide),
    To(ColumnTarget),
}

pub(crate) struct ColumnMovePlan {
    workspace: WorkspaceRef,
    current: ViewId,
    from: (usize, usize),
    to: (usize, usize),
    movement: ColumnMove,
}

/// what a directional action found on the strip
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) enum StripStep<T> {
    Done(T),
    End,
    OffStrip,
}

/// the focused window's place on its strip
pub(super) struct StripPosition {
    pub(super) workspace: WorkspaceRef,
    pub(super) runs: Vec<ColumnRun>,
    pub(super) column: usize,
    pub(super) member: usize,
}

impl DesktopState {
    pub(in crate::desktop) fn strip_focus_step(
        &mut self,
        current: ViewId,
        direction: Direction,
    ) -> StripStep<ViewId> {
        let Some(position) = self.strip_position(current) else {
            return StripStep::OffStrip;
        };
        let target = match StripHeading::of(self.strip_axes(position.workspace), direction) {
            StripHeading::Along(side) => neighbor(position.column, side, position.runs.len())
                .and_then(|index| position.runs.get(index))
                .and_then(|run| self.most_recent(run.members.iter().copied())),
            StripHeading::Across { after } => {
                let tabs = self
                    .group_members(current)
                    .into_iter()
                    .filter(|id| self.is_normal_tiled_participant(*id))
                    .collect::<Vec<_>>();
                let members = if tabs.is_empty() {
                    &position.runs[position.column].members
                } else {
                    &tabs
                };
                members
                    .iter()
                    .position(|id| *id == current)
                    .and_then(|index| member_neighbor(index, after))
                    .and_then(|index| members.get(index))
                    .copied()
            }
        };
        target.map_or(StripStep::End, StripStep::Done)
    }

    /// the column at the far end of the strip, when wrap_focus is on
    pub(in crate::desktop) fn strip_wrap_target(
        &mut self,
        current: ViewId,
        direction: Direction,
    ) -> Option<ViewId> {
        if !self.scrolling.wrap_focus() {
            return None;
        }
        let position = self.strip_position(current)?;
        if position.runs.len() < 2 {
            return None;
        }
        let run = match StripHeading::of(self.strip_axes(position.workspace), direction) {
            StripHeading::Along(ColumnSide::Left) => position.runs.last(),
            StripHeading::Along(ColumnSide::Right) => position.runs.first(),
            StripHeading::Across { .. } => return None,
        };
        let target = run.and_then(|run| self.most_recent(run.members.iter().copied()))?;
        debug!(
            view = target.number(),
            ?direction,
            "focus wrapped to the far end of the strip"
        );
        Some(target)
    }

    pub(in crate::desktop) fn strip_move(
        &mut self,
        current: ViewId,
        direction: Direction,
    ) -> StripStep<()> {
        let Some(position) = self.strip_position(current) else {
            return StripStep::OffStrip;
        };
        let moved = match StripHeading::of(self.strip_axes(position.workspace), direction) {
            StripHeading::Along(side) => {
                if self.view(current).is_none_or(|view| view.group.is_none())
                    && position.runs[position.column].members.len() > 1
                {
                    self.expel(&position, current, side)
                } else {
                    self.swap_columns(&position, side)
                }
            }
            StripHeading::Across { after } => self.swap_members(&position, after),
        };
        if !moved {
            return StripStep::End;
        }
        self.settle_strip_change(position.workspace, current);
        StripStep::Done(())
    }

    pub(crate) fn consume_or_expel(&mut self, side: ColumnSide) -> bool {
        let Some((current, position)) = self.focused_strip_position("consume_or_expel") else {
            return false;
        };
        let changed = if position.runs[position.column].members.len() > 1
            || self.group_members(current).len() > 1
        {
            self.expel(&position, current, side)
        } else {
            self.consume(&position, current, side)
        };
        if changed {
            self.settle_strip_change(position.workspace, current);
        }
        changed
    }

    pub(crate) fn plan_column_move(&self, movement: ColumnMove) -> Option<ColumnMovePlan> {
        let Some(current) = self.focused() else {
            debug!("column move refused: no focused window");
            return None;
        };
        let workspace = self.workspace_for_view(current)?;
        let order = &self.column_action_workspace(workspace)?.tiled_order;
        let runs = self.raw_column_runs(order);
        let Some(column) = runs.iter().position(|run| {
            run.members
                .iter()
                .any(|index| order.get(*index) == Some(&current))
        }) else {
            debug!(
                ?current,
                "column move refused: focused window is outside the strip"
            );
            return None;
        };
        let target = match movement {
            ColumnMove::Step(side) => neighbor(column, side, runs.len()),
            ColumnMove::To(target) => column_target_index(target, runs.len()),
        };
        let Some(target) = target.filter(|target| *target != column) else {
            debug!(?movement, "column move kept its position");
            return None;
        };
        let from = runs.get(column)?;
        let to = runs.get(target)?;
        Some(ColumnMovePlan {
            workspace,
            current,
            from: (from.start, from.end),
            to: (to.start, to.end),
            movement,
        })
    }

    pub(crate) fn move_column(&mut self, plan: ColumnMovePlan) -> bool {
        let Some(workspace) = self.workspace_mut(plan.workspace) else {
            return false;
        };
        match plan.movement {
            ColumnMove::Step(_) => {
                order::swap_spans(&mut workspace.tiled_order, plan.from, plan.to)
            }
            ColumnMove::To(_) => order::move_span(&mut workspace.tiled_order, plan.from, plan.to),
        }
        self.settle_strip_change(plan.workspace, plan.current);
        true
    }

    pub(crate) fn column_focus_target(&self, target: ColumnTarget) -> Option<ViewId> {
        let Some(workspace) = self.selected_workspace_id() else {
            debug!("column focus refused: no selected workspace");
            return None;
        };
        let order = &self.column_action_workspace(workspace)?.tiled_order;
        let runs = self.raw_column_runs(order);
        let index = column_target_index(target, runs.len())?;
        self.most_recent(
            runs.get(index)?
                .members
                .iter()
                .filter_map(|index| order.get(*index).copied()),
        )
    }

    pub(super) fn column_action_workspace(
        &self,
        workspace: WorkspaceRef,
    ) -> Option<&crate::desktop::WorkspaceRecord> {
        let Some(record) = self
            .workspace(workspace)
            .filter(|record| record.layout == LayoutKind::Scrolling)
        else {
            debug!("column action refused: the workspace is not scrolling");
            return None;
        };
        if self.cover_for_workspace(workspace).is_some() {
            debug!("column action refused: a window covers the workspace");
            return None;
        }
        Some(record)
    }

    pub(super) fn focused_strip_position(
        &mut self,
        action: &str,
    ) -> Option<(ViewId, StripPosition)> {
        let Some(current) = self.focused() else {
            debug!(action, "column action ignored: no window is focused");
            return None;
        };
        if self.is_covering(current) {
            debug!(
                action,
                view = current.number(),
                "column action ignored: the focused window covers its workspace"
            );
            return None;
        }
        let position = self.strip_position(current);
        if position.is_none() {
            debug!(
                action,
                view = current.number(),
                "column action ignored: the focused window is not in a scrolling column"
            );
        }
        position.map(|position| (current, position))
    }

    pub(super) fn strip_position(&mut self, id: ViewId) -> Option<StripPosition> {
        let workspace = self.workspace_for_view(id)?;
        if self.workspace(workspace)?.layout != LayoutKind::Scrolling
            || !self.is_normal_tiled_participant(id)
        {
            return None;
        }
        let runs = self.column_runs(workspace);
        let (column, member) = runs.iter().enumerate().find_map(|(column, run)| {
            run.members
                .iter()
                .position(|member| *member == id)
                .map(|member| (column, member))
        })?;
        Some(StripPosition {
            workspace,
            runs,
            column,
            member,
        })
    }

    fn swap_columns(&mut self, position: &StripPosition, side: ColumnSide) -> bool {
        let Some(other) = neighbor(position.column, side, position.runs.len())
            .and_then(|index| position.runs.get(index))
        else {
            return false;
        };
        let own = &position.runs[position.column];
        let Some(workspace) = self.workspace_mut(position.workspace) else {
            return false;
        };
        order::swap_spans(
            &mut workspace.tiled_order,
            (own.start, own.end),
            (other.start, other.end),
        );
        true
    }

    fn swap_members(&mut self, position: &StripPosition, after: bool) -> bool {
        let members = &position.runs[position.column].members;
        let (Some(own), Some(other)) = (
            members.get(position.member).copied(),
            member_neighbor(position.member, after)
                .and_then(|index| members.get(index))
                .copied(),
        ) else {
            return false;
        };
        let projection = self.tiled_projection(position.workspace);
        let (Some(first), Some(second)) = (projection.span_for(own), projection.span_for(other))
        else {
            return false;
        };
        let Some(workspace) = self.workspace_mut(position.workspace) else {
            return false;
        };
        order::swap_spans(&mut workspace.tiled_order, first, second);
        true
    }

    /// takes "current" out of its column into a new column beside it
    fn expel(&mut self, position: &StripPosition, current: ViewId, side: ColumnSide) -> bool {
        let run = &position.runs[position.column];
        self.detach_group(current);
        let column = self.next_column();
        if let Some(view) = self.views.iter_mut().find(|view| view.id == current) {
            view.column = Some(column);
        }
        // current lies inside its own columns span, so removing it shifts
        // only the spans end
        let destination = match side {
            ColumnSide::Left => run.start,
            ColumnSide::Right => run.end,
        };
        self.reinsert(position.workspace, current, destination)
    }

    fn consume(&mut self, position: &StripPosition, current: ViewId, side: ColumnSide) -> bool {
        let Some(target) = neighbor(position.column, side, position.runs.len())
            .and_then(|index| position.runs.get(index))
        else {
            return false;
        };
        let target_group = target
            .members
            .first()
            .and_then(|id| self.view(*id))
            .and_then(|view| view.group);
        if target_group.is_some_and(|group| !self.group_accepts_member(group)) {
            return false;
        }
        let weights = target
            .members
            .first()
            .and_then(|id| self.view(*id))
            .map(|view| view.slot_weights());
        self.detach_group(current);
        self.join_column(current, target.column);
        if let Some(view) = self.views.iter_mut().find(|view| view.id == current) {
            view.group = target_group;
            if target_group.is_some()
                && let Some(weights) = weights
            {
                view.set_slot_weights(weights);
            }
        }
        // a column to the right loses one index when current leaves before it
        let destination = match side {
            ColumnSide::Left => target.end + 1,
            ColumnSide::Right => target.end,
        };
        self.reinsert(position.workspace, current, destination)
    }

    fn reinsert(&mut self, workspace: WorkspaceRef, id: ViewId, destination: usize) -> bool {
        let Some(record) = self.workspace_mut(workspace) else {
            return false;
        };
        let Some(from) = record.tiled_order.iter().position(|view| *view == id) else {
            return false;
        };
        record.tiled_order.remove(from);
        let destination = destination.min(record.tiled_order.len());
        record.tiled_order.insert(destination, id);
        true
    }

    pub(in crate::desktop) fn column_span(
        &self,
        id: ViewId,
        geometry: &[(ViewId, LayoutRect)],
    ) -> Option<LayoutRect> {
        let own = geometry
            .iter()
            .find_map(|(candidate, rect)| (*candidate == id).then_some(*rect))?;
        let on_strip = self
            .workspace_for_view(id)
            .and_then(|workspace| self.workspace(workspace))
            .is_some_and(|workspace| workspace.layout == LayoutKind::Scrolling);
        let column = self.view(id).and_then(|view| view.column);
        let (true, Some(column)) = (on_strip && self.is_normal_tiled_participant(id), column)
        else {
            return Some(own);
        };
        let span = geometry
            .iter()
            .filter(|(member, _)| {
                self.view(*member).and_then(|view| view.column) == Some(column)
                    && self.is_normal_tiled_participant(*member)
            })
            .fold(own, |span, (_, rect)| union(span, *rect));
        Some(span)
    }

    pub(super) fn strip_axes(&self, workspace: WorkspaceRef) -> StripAxes {
        StripAxes::new(self.strip_direction(workspace))
    }

    fn settle_strip_change(&mut self, workspace: WorkspaceRef, current: ViewId) {
        self.retile_workspace(workspace);
        self.reveal_view(current);
    }
}

fn union(first: LayoutRect, second: LayoutRect) -> LayoutRect {
    let left = first.location.0.min(second.location.0);
    let top = first.location.1.min(second.location.1);
    let right = (first.location.0.saturating_add(first.size.0))
        .max(second.location.0.saturating_add(second.size.0));
    let bottom = (first.location.1.saturating_add(first.size.1))
        .max(second.location.1.saturating_add(second.size.1));
    LayoutRect::new((left, top), (right - left, bottom - top))
}

fn member_neighbor(member: usize, after: bool) -> Option<usize> {
    if after {
        Some(member + 1)
    } else {
        member.checked_sub(1)
    }
}

fn neighbor(index: usize, side: ColumnSide, len: usize) -> Option<usize> {
    match side {
        ColumnSide::Left => index.checked_sub(1),
        ColumnSide::Right => Some(index + 1).filter(|index| *index < len),
    }
}

fn column_target_index(target: ColumnTarget, len: usize) -> Option<usize> {
    let Some(last) = len.checked_sub(1) else {
        debug!("column action refused: the strip is empty");
        return None;
    };
    Some(match target {
        ColumnTarget::First => 0,
        ColumnTarget::Last => last,
        ColumnTarget::Position(position) => {
            if position.get() > len {
                debug!(
                    requested = position.get(),
                    resolved = len,
                    "column position clamped to the strip end"
                );
            }
            (position.get() - 1).min(last)
        }
    })
}
