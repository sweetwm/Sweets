use super::{
    CycleDirection, DesktopState, Direction, OutputId, ViewId, ViewLifecycle, ViewMode,
    WorkspaceId, WorkspaceRef, floating, scrolling::ColumnId,
};
#[cfg(test)]
use super::{OutputDescriptor, WorkspaceSnapshotError};
use crate::layout::LayoutRect;

#[derive(Clone, Copy)]
pub(super) enum FloatingMigration {
    Translate,
    Preserve,
}

/// a numbered destination resolved before input or presentation changes
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkspaceMoveTarget {
    pub(crate) workspace: WorkspaceId,
    output: Option<OutputId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceMoveError {
    OutputNotFound,
    WorkspaceNotFound,
    MonitorPin,
}

#[derive(Clone, Copy)]
pub(super) enum WorkspaceOutput {
    Follow(OutputId),
    PreserveSelection(OutputId),
}

impl WorkspaceOutput {
    fn id(self) -> OutputId {
        match self {
            Self::Follow(output) | Self::PreserveSelection(output) => output,
        }
    }
}

/// where a tiled view moved to another workspace enters its order
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TiledEntry<'a> {
    /// the destinations own rule
    Default,
    /// an index chosen for this move
    At(usize),
    /// the slot the view left there, which keeps its scrolling column
    Restored(usize),
    GroupRestored(usize, super::GroupId),
    /// one raw group run, inserted atomically before either workspace retiles
    Group {
        index: Option<usize>,
        group: super::GroupId,
        members: Option<&'a [ViewId]>,
    },
    /// a complete raw scrolling column, retaining each member's group and sizing
    Column(ColumnId),
    /// an index inside this scrolling column which the view joins
    Joined(usize, ColumnId),
}

/// an immutable proposal, computed by the same policy a committed switch uses
#[derive(Clone)]
pub(crate) struct WorkspacePreview {
    pub(crate) source: WorkspaceId,
    pub(crate) target: WorkspaceId,
    pub(crate) output_name: String,
    pub(crate) bounds: LayoutRect,
    pub(crate) views: Vec<(ViewId, LayoutRect, LayoutRect)>,
}

impl DesktopState {
    /// computes only presentation data. No proposed desktop state survives this call
    #[cfg(test)]
    pub(crate) fn preview_workspace(&self, target: WorkspaceId) -> Option<WorkspacePreview> {
        let output = self.selected_output_record()?;
        self.preview_workspace_on(&output.name, target)
    }

    /// computes a preview for the named output without changing selection
    pub(crate) fn preview_workspace_on(
        &self,
        output_name: &str,
        target: WorkspaceId,
    ) -> Option<WorkspacePreview> {
        if self.special_workspace_active() || !self.workspace_enabled(target) {
            return None;
        }
        let output = self
            .outputs
            .iter()
            .find(|output| output.name == output_name)?;
        let source = output.workspace?;
        // Reusing the policy also covers output pins, per-monitor identities,
        // fullscreen, scrolling cameras and floating placement without a second
        // implementation. This copy exists only while preparing a gesture
        let mut proposed = self.clone();
        if !proposed.select_output_named(output_name) {
            return None;
        }
        if !proposed.switch_workspace(target) {
            return None;
        }
        let destination = proposed.selected_output_record()?;
        let target = destination.workspace?;
        if destination.id != output.id || target == source {
            return None;
        }
        let views = proposed
            .stacking_top_to_bottom()
            .filter(|id| !proposed.is_pinned(*id))
            .filter(|id| proposed.workspace_for_view(*id) == Some(target.into()))
            .filter_map(|id| Some((id, proposed.target(id)?, proposed.content_target(id)?)))
            .collect();
        Some(WorkspacePreview {
            source,
            target,
            output_name: output.name.clone(),
            bounds: output.bounds,
            views,
        })
    }

    pub(crate) fn workspace_on_output(&self, output_name: &str) -> Option<WorkspaceId> {
        self.outputs
            .iter()
            .find(|output| output.name == output_name)
            .and_then(|output| output.workspace)
    }

    /// numbered neighbour of the workspace shown on the selected output
    pub(crate) fn relative_workspace(
        &self,
        direction: CycleDirection,
        wrap: bool,
        skip_empty: bool,
    ) -> Option<WorkspaceId> {
        if self.special_workspace_active() && !self.hide_special_on_workspace_change {
            return None;
        }
        let output = self.selected_output_record()?;
        self.relative_workspace_from(output, direction, wrap, skip_empty)
    }

    /// numbered neighbour of the workspace shown on one named output
    pub(crate) fn relative_workspace_on(
        &self,
        output_name: &str,
        direction: CycleDirection,
        wrap: bool,
        skip_empty: bool,
    ) -> Option<WorkspaceId> {
        let output = self
            .outputs
            .iter()
            .find(|output| output.name == output_name)?;
        self.relative_workspace_from(output, direction, wrap, skip_empty)
    }

    fn relative_workspace_from(
        &self,
        output: &super::OutputRecord,
        direction: CycleDirection,
        wrap: bool,
        skip_empty: bool,
    ) -> Option<WorkspaceId> {
        let current = output.workspace?;
        let mut number = current.number();
        for _ in 0..self.workspace_count {
            number = match direction {
                CycleDirection::Next if number < self.workspace_count => number + 1,
                CycleDirection::Previous if number > 1 => number - 1,
                CycleDirection::Next if wrap => 1,
                CycleDirection::Previous if wrap => self.workspace_count,
                CycleDirection::Next | CycleDirection::Previous => return None,
            };
            if number == current.number() {
                return Some(current);
            }
            let Some(candidate) =
                self.resolve_workspace_request(WorkspaceId::from_number(number)?, Some(output.id))
            else {
                continue;
            };
            if !skip_empty || self.workspace_is_occupied(candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// Lowest numbered empty workspace that can open on the selected output.
    pub(crate) fn first_empty_workspace(&self) -> Option<WorkspaceId> {
        if self.special_workspace_active() && !self.hide_special_on_workspace_change {
            return None;
        }
        let selected = self.selected_output_record()?;
        let current = selected.workspace?;
        (1..=self.workspace_count).find_map(|number| {
            let candidate = WorkspaceId {
                number,
                output: current.output(),
            };
            if self.workspace(candidate.into()).is_none()
                || self.workspace_is_occupied(candidate)
                || self
                    .output_id_for_workspace(candidate.into())
                    .is_some_and(|output| output != selected.id)
                || !self.workspace_pin_allows_output(candidate, selected.id)
            {
                return None;
            }
            let other_home = self.workspace_retains_home(candidate)
                && self
                    .workspace(candidate.into())
                    .and_then(|workspace| workspace.home_output)
                    .is_some_and(|home| {
                        home != selected.id && self.outputs.iter().any(|output| output.id == home)
                    });
            (!other_home).then_some(candidate)
        })
    }

    pub(crate) fn selected_workspace_is_empty(&self) -> bool {
        !self.special_workspace_active()
            && self
                .selected_output_record()
                .and_then(|output| output.workspace)
                .is_some_and(|workspace| !self.workspace_is_occupied(workspace))
    }

    pub(super) fn workspace_is_occupied(&self, workspace: WorkspaceId) -> bool {
        self.views.iter().any(|view| {
            view.lifecycle == ViewLifecycle::Mapped
                && view.workspace == workspace.into()
                && view.active_pin().is_none()
        })
    }

    pub(crate) fn switch_workspace(&mut self, workspace: WorkspaceId) -> bool {
        if !self.workspace_enabled(workspace) {
            return false;
        }
        let Some(workspace) = self.resolve_workspace_request(workspace, self.selected_output)
        else {
            return false;
        };
        let previous_output = self.selected_output;
        if let Some(output) = self.output_id_for_workspace(workspace.into()) {
            self.set_selected_output(Some(output));
            self.repair_workspace_focus(workspace.into());
            return previous_output != Some(output);
        }

        let Some(current) = self
            .selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
        else {
            return false;
        };
        let retains_home = self.workspace_retains_home(workspace);
        let remembered_home = self
            .workspace(workspace.into())
            .and_then(|workspace| workspace.home_output)
            .filter(|home| self.outputs.iter().any(|output| output.id == *home));
        let target = if retains_home {
            remembered_home.unwrap_or(current)
        } else {
            current
        };
        let displaced = self
            .outputs
            .iter()
            .find(|output| output.id == target)
            .and_then(|output| output.workspace);
        let bounds = self
            .outputs
            .iter()
            .find(|output| output.id == target)
            .map(|output| output.work_area);
        let Some(output) = self.outputs.iter_mut().find(|output| output.id == target) else {
            return false;
        };
        if output.workspace != Some(workspace) {
            output.previous_workspace = output.workspace;
        }
        output.workspace = Some(workspace);
        self.set_selected_output(Some(target));
        if let Some(bounds) = bounds {
            let update_home = !retains_home
                || self
                    .workspace(workspace.into())
                    .is_some_and(|workspace| workspace.home_output.is_none());
            self.relocate_workspace(workspace, bounds, update_home.then_some(target));
        }
        if let Some(displaced) = displaced {
            self.retile_workspace(displaced.into());
        }
        self.retile_workspace(workspace.into());
        self.carry_pinned_views();
        self.hide_special_on_changed_outputs(&[target]);
        if let Some(displaced) = displaced {
            self.carry_sticky_scratchpads(target, displaced, workspace);
        }
        self.hide_stale_scratchpads();
        self.repair_workspace_focus(workspace.into());
        self.remember_output_assignments_from_active();
        true
    }

    /// whether the requested shared workspace is visible elsewhere and movable
    pub(crate) fn can_swap_visible_workspace(&self, workspace: WorkspaceId) -> bool {
        if self.workspace_mode != sweets_config::WorkspaceMode::Shared
            || !self.workspace_enabled(workspace)
            || self.workspace_pinned(workspace)
        {
            return false;
        }
        let Some(selected) = self.selected_output else {
            return false;
        };
        self.output_id_for_workspace(workspace.into())
            .is_some_and(|output| output != selected)
    }

    /// exchanges the requested visible workspace with the selected output
    pub(crate) fn swap_visible_workspace(&mut self, workspace: WorkspaceId) -> bool {
        if !self.can_swap_visible_workspace(workspace) {
            return false;
        }
        let Some(target) = self.output_id_for_workspace(workspace.into()) else {
            return false;
        };
        self.swap_output_workspaces(target)
    }

    pub(crate) fn swap_workspace_with_adjacent_output(&mut self, direction: Direction) -> bool {
        let Some(target) = self.adjacent_output(direction) else {
            tracing::debug!(?direction, "workspace swap refused: no adjacent output");
            return false;
        };
        self.swap_output_workspaces(target)
    }

    pub(crate) fn swap_workspace_with_cycled_output(&mut self, direction: CycleDirection) -> bool {
        let Some(target) = self.cycled_output(direction) else {
            tracing::debug!(?direction, "workspace swap refused: no other output");
            return false;
        };
        self.swap_output_workspaces(target)
    }

    fn workspace_pinned(&self, workspace: WorkspaceId) -> bool {
        self.workspace_pins
            .iter()
            .any(|pin| pin.workspace.number() == workspace.number())
    }

    fn swap_output_workspaces(&mut self, target: OutputId) -> bool {
        if self.workspace_mode != sweets_config::WorkspaceMode::Shared {
            tracing::debug!("workspace swap refused: workspace_mode is per_monitor");
            return false;
        }
        if self.special_workspace_active() {
            tracing::debug!("workspace swap refused: selected output shows the special workspace");
            return false;
        }
        let Some(source) = self.selected_output else {
            return false;
        };
        let Some(source_index) = self.outputs.iter().position(|output| output.id == source) else {
            return false;
        };
        let Some(target_index) = self.outputs.iter().position(|output| output.id == target) else {
            return false;
        };
        if source_index == target_index {
            return false;
        }
        let (Some(source_workspace), Some(target_workspace)) = (
            self.outputs[source_index].workspace,
            self.outputs[target_index].workspace,
        ) else {
            tracing::debug!("workspace swap refused: an output has no numbered workspace");
            return false;
        };
        if self.workspace_pinned(source_workspace) || self.workspace_pinned(target_workspace) {
            tracing::debug!("workspace swap refused: a workspace is pinned to an output");
            return false;
        }

        let source_bounds = self.outputs[source_index].work_area;
        let target_bounds = self.outputs[target_index].work_area;
        self.outputs[source_index].previous_workspace = Some(source_workspace);
        self.outputs[target_index].previous_workspace = Some(target_workspace);
        self.outputs[source_index].workspace = Some(target_workspace);
        self.outputs[target_index].workspace = Some(source_workspace);
        self.relocate_workspace(source_workspace, target_bounds, Some(target));
        self.relocate_workspace(target_workspace, source_bounds, Some(source));
        // Carry pinned views before retile, while their output-space rectangle
        // still belongs to the output that keeps them.
        self.carry_pinned_views();
        self.retile_workspace(source_workspace.into());
        self.retile_workspace(target_workspace.into());
        self.hide_special_on_changed_outputs(&[source, target]);
        self.hide_stale_scratchpads();
        self.repair_workspace_focus(source_workspace.into());
        self.repair_workspace_focus(target_workspace.into());
        self.remember_output_assignments_from_active();
        true
    }

    pub(crate) fn selected_output_shows(&self, workspace: WorkspaceId) -> bool {
        if !self.workspace_enabled(workspace) {
            return false;
        }
        let Some(resolved) = self.resolve_workspace_request(workspace, self.selected_output) else {
            return false;
        };
        self.selected_output_record()
            .is_some_and(|output| output.workspace == Some(resolved))
    }

    /// the workspace the selected output showed before its last explicit switch
    pub(crate) fn previous_workspace_of_selected_output(&self) -> Option<WorkspaceId> {
        self.selected_output_record()
            .and_then(|output| output.previous_workspace)
    }

    /// forget every remembered previous workspace
    pub(crate) fn forget_previous_workspaces(&mut self) {
        for output in &mut self.outputs {
            output.previous_workspace = None;
        }
    }

    fn selected_output_record(&self) -> Option<&super::OutputRecord> {
        let selected = self.selected_output?;
        self.outputs.iter().find(|output| output.id == selected)
    }

    pub(super) fn workspace_retains_home(&self, workspace: WorkspaceId) -> bool {
        self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor
            || self
                .workspace_pins
                .iter()
                .any(|pin| pin.workspace.number() == workspace.number())
            || self.workspace(workspace.into()).is_some_and(|workspace| {
                !workspace.tiled_order.is_empty() || !workspace.floating_stack.is_empty()
            })
    }

    pub(crate) fn move_focused_to_workspace(&mut self, target: WorkspaceId, follow: bool) -> bool {
        let preferred_output = self
            .focused()
            .and_then(|view| self.workspace_for_view(view))
            .and_then(|workspace| {
                self.output_id_for_workspace(workspace)
                    .or_else(|| workspace.numbered().and_then(WorkspaceId::output))
            })
            .or(self.selected_output);
        let Some(target) = self.resolve_workspace_request(target, preferred_output) else {
            return false;
        };
        if !self.move_focused_between_workspaces(target.into(), None) {
            return false;
        }
        if follow {
            self.switch_workspace(target);
        }
        true
    }

    pub(crate) fn resolve_view_workspace_move(
        &self,
        view: ViewId,
        target: WorkspaceId,
        output_name: Option<&str>,
    ) -> Result<WorkspaceMoveTarget, WorkspaceMoveError> {
        if let Some(name) = output_name {
            let workspace = self
                .workspace_identity(target.number(), Some(name))
                .map_err(|_| WorkspaceMoveError::OutputNotFound)?
                .ok_or(WorkspaceMoveError::WorkspaceNotFound)?;
            let output = self
                .outputs
                .iter()
                .find(|output| output.name == name)
                .map(|output| output.id)
                .ok_or(WorkspaceMoveError::OutputNotFound)?;
            if self.resolve_workspace_request(target, Some(output)) != Some(workspace) {
                return Err(WorkspaceMoveError::MonitorPin);
            }
            return Ok(WorkspaceMoveTarget {
                workspace,
                output: Some(output),
            });
        }
        let preferred_output = self
            .workspace_for_view(view)
            .and_then(|workspace| {
                self.output_id_for_workspace(workspace)
                    .or_else(|| workspace.numbered().and_then(WorkspaceId::output))
            })
            .or(self.selected_output);
        let workspace = self
            .resolve_workspace_request(target, preferred_output)
            .filter(|workspace| self.workspace_enabled(*workspace))
            .ok_or(WorkspaceMoveError::WorkspaceNotFound)?;
        Ok(WorkspaceMoveTarget {
            workspace,
            output: None,
        })
    }

    pub(crate) fn move_view_to_workspace(
        &mut self,
        view: ViewId,
        target: WorkspaceMoveTarget,
    ) -> bool {
        self.move_view_preserving_destination_focus(
            view,
            target.workspace.into(),
            None,
            target.output,
        )
    }

    pub(super) fn move_view_preserving_destination_focus(
        &mut self,
        view: ViewId,
        target: WorkspaceRef,
        entering: Option<Direction>,
        output: Option<OutputId>,
    ) -> bool {
        if !self.is_mapped(view) {
            return false;
        }
        let previous_target_focus = self
            .workspace(target)
            .and_then(|workspace| workspace.focused);
        let entry = self.entry_index(view, target, entering);
        if !self.move_view_between_workspaces_at(
            view,
            target,
            output.map(WorkspaceOutput::PreserveSelection),
            entry,
            FloatingMigration::Translate,
        ) {
            return false;
        }
        if let Some(previous) = previous_target_focus.filter(|focused| self.is_focusable(*focused))
            && let Some(workspace) = self.workspace_mut(target)
        {
            workspace.focused = Some(previous);
        }
        true
    }

    pub(in crate::desktop) fn resolve_workspace_request(
        &self,
        workspace: WorkspaceId,
        preferred_output: Option<OutputId>,
    ) -> Option<WorkspaceId> {
        // a connected pin elsewhere also overrides an identity that names its output
        if self.workspace_mode == sweets_config::WorkspaceMode::Shared
            || workspace
                .output()
                .is_some_and(|output| self.workspace_pin_allows_output(workspace, output))
        {
            return self
                .workspace(workspace.into())
                .and_then(|record| record.id.numbered());
        }
        let pin = self
            .workspace_pins
            .iter()
            .find(|pin| pin.workspace.number() == workspace.number());
        let pinned_output = pin
            .and_then(|pin| self.resolve_workspace_pin(pin, &self.outputs))
            .or_else(|| {
                let pin = pin?;
                pin.monitors.iter().find_map(|selector| {
                    self.output_memory
                        .iter()
                        .find(|memory| selector.connector() == Some(memory.name.as_str()))
                        .map(|memory| memory.id)
                })
            });
        for output in [
            pinned_output,
            preferred_output,
            self.outputs.first().map(|output| output.id),
        ]
        .into_iter()
        .flatten()
        {
            let resolved = WorkspaceId::for_output(workspace.number(), output);
            if let Some(record) = self.workspace(resolved.into()) {
                return record.id.numbered();
            }
        }
        None
    }

    pub(super) fn carry_group_entry<'a>(
        &self,
        id: ViewId,
        entry: TiledEntry<'a>,
    ) -> TiledEntry<'a> {
        let Some(group) = self.view(id).and_then(|view| view.group) else {
            return entry;
        };
        let index = match entry {
            TiledEntry::Column(_) => return entry,
            TiledEntry::Default => None,
            TiledEntry::Group { index, .. } => index,
            TiledEntry::At(index)
            | TiledEntry::Restored(index)
            | TiledEntry::GroupRestored(index, _)
            | TiledEntry::Joined(index, _) => Some(index),
        };
        TiledEntry::Group {
            index,
            group,
            members: None,
        }
    }

    pub(super) fn move_focused_between_workspaces(
        &mut self,
        target: WorkspaceRef,
        follow_output: Option<OutputId>,
    ) -> bool {
        self.move_focused_between_workspaces_entering(target, follow_output, None)
    }

    pub(super) fn move_focused_between_workspaces_entering(
        &mut self,
        target: WorkspaceRef,
        follow_output: Option<OutputId>,
        entering: Option<Direction>,
    ) -> bool {
        let Some(view_id) = self.focused() else {
            return false;
        };
        let entry = self.entry_index(view_id, target, entering);
        let moved = self.move_view_between_workspaces_at(
            view_id,
            target,
            follow_output.map(WorkspaceOutput::Follow),
            self.carry_group_entry(view_id, entry),
            FloatingMigration::Translate,
        );
        if moved {
            self.reveal_view(view_id);
        }
        moved
    }

    pub(super) fn move_view_between_workspaces(
        &mut self,
        view_id: super::ViewId,
        target: WorkspaceRef,
        follow_output: Option<OutputId>,
    ) -> bool {
        self.move_view_between_workspaces_at(
            view_id,
            target,
            follow_output.map(WorkspaceOutput::Follow),
            TiledEntry::Default,
            FloatingMigration::Translate,
        )
    }

    pub(super) fn move_view_between_workspaces_at(
        &mut self,
        view_id: super::ViewId,
        target: WorkspaceRef,
        output: Option<WorkspaceOutput>,
        tiled_entry: TiledEntry<'_>,
        floating_migration: FloatingMigration,
    ) -> bool {
        if target
            .numbered()
            .is_some_and(|workspace| !self.workspace_enabled(workspace))
        {
            return false;
        }
        let Some(source) = self.workspace_for_view(view_id) else {
            return false;
        };
        if source == target {
            return false;
        }
        if self.workspace(target).is_none() {
            return false;
        }
        let scratchpad_members = source.is_scratchpad().then(|| {
            self.views
                .iter()
                .filter(|view| view.workspace == source)
                .map(|view| view.id)
                .collect::<Vec<_>>()
        });
        let members = if let Some(members) = scratchpad_members {
            self.detach_scratchpad_for_move(view_id);
            members
        } else {
            match tiled_entry {
                TiledEntry::Group { members, .. } => {
                    members.map_or_else(|| self.group_members(view_id), <[_]>::to_vec)
                }
                TiledEntry::Column(column) => {
                    let Some(run) = self
                        .column_runs(source)
                        .into_iter()
                        .find(|run| run.column == column)
                    else {
                        return false;
                    };
                    self.workspace(source)
                        .and_then(|workspace| workspace.tiled_order.get(run.start..=run.end))
                        .unwrap_or_default()
                        .to_vec()
                }
                _ => vec![view_id],
            }
        };
        if members.is_empty() || self.workspace(target).is_none() {
            return false;
        }
        // floating former members retain their source column's size policy
        let tiled_entry = match tiled_entry {
            TiledEntry::Column(column)
                if self
                    .views
                    .iter()
                    .any(|view| view.column == Some(column) && !members.contains(&view.id)) =>
            {
                TiledEntry::Column(self.next_column())
            }
            entry => entry,
        };
        let target_retains_home = target
            .numbered()
            .is_some_and(|workspace| self.workspace_retains_home(workspace));
        let source_output = self
            .output_id_for_workspace(source)
            .or_else(|| source.numbered().and_then(WorkspaceId::output))
            .or(self.selected_output);
        let target_output = output
            .map(WorkspaceOutput::id)
            .or_else(|| self.output_id_for_workspace(target))
            .or_else(|| {
                target
                    .is_special()
                    .then_some(self.special_output())
                    .flatten()
            })
            .or_else(|| (!target_retains_home).then_some(source_output).flatten());
        self.exit_cover(target);
        let source_bounds = self.bounds_for_workspace(source);
        let target_output_bounds = target_output.and_then(|output_id| {
            self.outputs
                .iter()
                .find(|output| output.id == output_id)
                .map(|output| (output.bounds_for_workspace(target), output.bounds))
        });
        let target_bounds = target_output_bounds
            .map(|(work_area, _)| work_area)
            .or_else(|| self.bounds_for_workspace(target));
        let target_full_bounds = target_output_bounds
            .map(|(_, bounds)| bounds)
            .or_else(|| self.full_bounds_for_workspace(target));
        let tiled_index = match tiled_entry {
            TiledEntry::At(index)
            | TiledEntry::Restored(index)
            | TiledEntry::GroupRestored(index, _)
            | TiledEntry::Joined(index, _) => Some(index),
            TiledEntry::Group { index, .. } => {
                index.or_else(|| self.scrolling_insertion_index(target))
            }
            TiledEntry::Default | TiledEntry::Column(_) => self.scrolling_insertion_index(target),
        };
        for (offset, member) in members.iter().copied().enumerate() {
            let Some(index) = self.views.iter().position(|view| view.id == member) else {
                continue;
            };
            let mode = self.views[index].mode;
            self.views[index].presentation = super::ViewPresentation::Normal;
            self.remove_from_workspace(source, member);
            self.views[index].workspace = target;
            self.views[index].group = match tiled_entry {
                TiledEntry::GroupRestored(_, group) | TiledEntry::Group { group, .. } => {
                    Some(group)
                }
                TiledEntry::Column(_) => self.views[index].group,
                _ => None,
            };
            // only a restored slot or a whole column retains its column identity
            match tiled_entry {
                TiledEntry::Restored(_) | TiledEntry::GroupRestored(_, _) => {}
                TiledEntry::Column(column) => self.views[index].column = Some(column),
                TiledEntry::Joined(_, column) => self.join_column(member, column),
                TiledEntry::Default | TiledEntry::At(_) | TiledEntry::Group { .. } => {
                    self.views[index].column = None
                }
            }
            if let (Some(geometry), Some(source_bounds), Some(target_bounds)) = (
                self.views[index].floating_geometry,
                source_bounds,
                target_bounds,
            ) {
                let geometry = match floating_migration {
                    FloatingMigration::Translate => LayoutRect::new(
                        (
                            target_bounds.location.0.saturating_add(
                                geometry.location.0.saturating_sub(source_bounds.location.0),
                            ),
                            target_bounds.location.1.saturating_add(
                                geometry.location.1.saturating_sub(source_bounds.location.1),
                            ),
                        ),
                        geometry.size,
                    ),
                    FloatingMigration::Preserve => geometry,
                };
                self.views[index].floating_geometry =
                    Some(floating::clamp_recoverable(geometry, target_bounds));
            }

            if let Some(workspace) = self.workspace_mut(target) {
                match mode {
                    ViewMode::Tiled => workspace.tiled_order.insert(
                        tiled_index
                            .unwrap_or(0)
                            .saturating_add(offset)
                            .min(workspace.tiled_order.len()),
                        member,
                    ),
                    ViewMode::Floating => workspace.floating_stack.push(member),
                }
                workspace.focused = Some(view_id);
                if !target.is_special() && (!target_retains_home || workspace.home_output.is_none())
                {
                    workspace.home_output = target_output;
                }
                if target.is_special() || !target_retains_home {
                    workspace.last_bounds = target_bounds;
                    workspace.last_full_bounds = target_full_bounds;
                }
            }
            self.rehome_pin(member, target, target_output);
        }
        if let Some(WorkspaceOutput::Follow(output)) = output {
            self.set_selected_output(Some(output));
        }
        self.repair_workspace_focus(source);
        self.retile_workspace(source);
        self.retile_workspace(target);
        if source.is_special() {
            self.retire_empty_special_workspaces();
        }
        true
    }

    #[cfg(test)]
    fn workspace_number_for_view(&self, id: ViewId) -> Option<u8> {
        self.workspace_for_view(id)
            .and_then(WorkspaceRef::numbered)
            .map(WorkspaceId::number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::DEFAULT_WORKSPACE;
    use crate::layout::{LayoutBorder, LayoutGaps, LayoutKind, MasterRatio};

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(DEFAULT_WORKSPACE)
    }

    fn two_output_desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    fn three_output_desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("middle", LayoutRect::new((800, 0), (900, 650))),
            OutputDescriptor::test("right", LayoutRect::new((1700, 0), (1000, 700))),
        ]);
        desktop
    }

    fn per_monitor_desktop() -> DesktopState {
        let mut desktop = DesktopState::new(
            LayoutKind::default(),
            MasterRatio::default(),
            sweets_config::MasterPosition::default(),
            LayoutGaps::default(),
            LayoutBorder::default(),
            sweets_config::WorkspaceMode::PerMonitor,
        );
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    #[test]
    fn workspace_round_trip_preserves_panel_reservations_and_floating_positions() {
        for mut desktop in [two_output_desktop(), per_monitor_desktop()] {
            assert!(desktop.focus_output(Direction::Right));
            assert!(desktop.switch_workspace(workspace(3)));
            let first = desktop.create_view(false).expect("first tiled view");
            let second = desktop.create_view(false).expect("second tiled view");
            let floating = desktop.create_view(true).expect("floating view");
            assert!(desktop.map_view(first));
            assert!(desktop.map_view(second));
            assert!(desktop.map_view(floating));
            let area = LayoutRect::new((800, 40), (1000, 660));
            assert!(desktop.set_output_work_areas(&[("right".to_owned(), area)]));
            let targets = [first, second, floating].map(|id| desktop.target(id));
            let peer = desktop.workspace_on_output("left");

            for _ in 0..3 {
                assert!(desktop.switch_workspace(workspace(10)));
                assert!(desktop.switch_workspace(workspace(3)));
                assert_eq!(
                    [first, second, floating].map(|id| desktop.target(id)),
                    targets,
                );
                assert_eq!(desktop.output_work_area("right"), Some(area));
                assert_eq!(desktop.workspace_on_output("left"), peer);
            }

            assert!(desktop.set_fullscreen(first, None, true));
            assert!(desktop.switch_workspace(workspace(10)));
            assert!(desktop.switch_workspace(workspace(3)));
            assert_eq!(desktop.target(first), desktop.output_bounds("right"));
            assert!(desktop.set_fullscreen(first, None, false));
            assert_eq!(desktop.target(first), targets[0]);
        }
    }

    #[test]
    fn workspace_snapshots_report_mapped_owners_including_minimized_and_carried_pin() {
        let mut desktop = two_output_desktop();
        let tiled = desktop.create_view(false).expect("tiled view");
        let floating = desktop.create_view(true).expect("floating view");
        assert!(desktop.map_view(tiled));
        assert!(desktop.map_view(floating));
        assert!(desktop.set_minimized(tiled, true));

        let first = desktop
            .workspace_snapshot(1, None)
            .expect("unambiguous")
            .expect("workspace one");
        assert_eq!(first.windows, vec![tiled, floating]);
        assert!(
            desktop
                .workspace_snapshot(3, None)
                .expect("unambiguous")
                .expect("workspace three")
                .windows
                .is_empty()
        );

        assert_eq!(
            desktop.set_view_pinned(floating, true),
            crate::desktop::pin::PinOutcome::Pinned
        );
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(
            desktop
                .workspace_snapshot(1, None)
                .expect("unambiguous")
                .expect("workspace one")
                .windows,
            vec![tiled]
        );
        assert_eq!(
            desktop
                .workspace_snapshot(3, None)
                .expect("unambiguous")
                .expect("workspace three")
                .windows,
            vec![floating]
        );
        assert!(desktop.unmap_view(floating));
        assert!(
            desktop
                .workspace_snapshot(3, None)
                .expect("unambiguous")
                .expect("workspace three")
                .windows
                .is_empty()
        );
    }

    #[test]
    fn preview_preserves_logical_state_and_matches_the_eventual_switch() {
        for mut desktop in [two_output_desktop(), per_monitor_desktop()] {
            let source = desktop.create_view(false).expect("source");
            desktop.map_view(source);
            desktop.switch_workspace(workspace(3));
            let neighbour = desktop.create_view(false).expect("neighbour");
            desktop.map_view(neighbour);
            desktop.switch_workspace(workspace(1));
            let before = desktop.workspace_snapshots();
            let recency = desktop.recent_views();
            let previous = desktop.previous_workspace_of_selected_output();
            let preview = desktop
                .preview_workspace(workspace(3))
                .expect("local preview");
            assert_eq!(desktop.workspace_snapshots(), before);
            assert_eq!(desktop.focused(), Some(source));
            assert_eq!(desktop.recent_views(), recency);
            assert_eq!(desktop.previous_workspace_of_selected_output(), previous);
            assert!(!desktop.is_visible(neighbour));
            assert_eq!(preview.output_name, "left");
            assert!(desktop.switch_workspace(preview.target));
            assert_eq!(
                preview.views,
                vec![(
                    neighbour,
                    desktop.target(neighbour).expect("outer"),
                    desktop.content_target(neighbour).expect("content")
                )]
            );
        }
    }

    #[test]
    fn relative_workspace_respects_bounds_wrap_occupancy_and_workspace_identity() {
        let mut desktop = two_output_desktop();
        desktop.replace_workspace_count(4);

        assert_eq!(
            desktop.relative_workspace(CycleDirection::Previous, false, false),
            None
        );
        assert_eq!(
            desktop.relative_workspace(CycleDirection::Previous, true, false),
            Some(workspace(4))
        );
        assert_eq!(
            desktop.relative_workspace(CycleDirection::Next, true, true),
            Some(workspace(1)),
            "a bounded full walk reports its source for the shell to reject"
        );

        assert!(desktop.switch_workspace(workspace(3)));
        let minimized = desktop.create_view(false).expect("minimized view");
        assert!(desktop.map_view(minimized));
        assert!(desktop.set_minimized(minimized, true));
        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(
            desktop.relative_workspace(CycleDirection::Next, false, true),
            Some(workspace(3)),
            "a minimized window still occupies its workspace"
        );

        assert!(desktop.focus_output(Direction::Right));
        let pinned = desktop.create_view(false).expect("pinned view");
        assert!(desktop.map_view(pinned));
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert_eq!(
            desktop.set_view_pinned(pinned, true),
            crate::desktop::pin::PinOutcome::Pinned
        );
        assert!(desktop.focus_output(Direction::Left));
        assert_eq!(
            desktop.relative_workspace(CycleDirection::Next, false, true),
            Some(workspace(3)),
            "a pinned window does not make every carried workspace occupied"
        );

        let per_monitor = per_monitor_desktop();
        let current = per_monitor
            .selected_numbered_workspace_id()
            .expect("selected workspace");
        let next = per_monitor
            .relative_workspace(CycleDirection::Next, false, false)
            .expect("next workspace");
        assert_eq!(next.number(), 2);
        assert_eq!(next.output(), current.output());
    }

    #[test]
    fn relative_workspace_checks_occupancy_on_the_pinned_output() {
        let mut desktop = per_monitor_desktop();
        let config = sweets_config::load_source(
            std::path::Path::new("relative-pin.lua"),
            br#"sweets.workspace(2, { monitor = "right" })"#,
        )
        .expect("workspace pin");
        desktop.replace_workspace_rules(config.workspace_rules());
        assert!(desktop.switch_workspace(workspace(2)));
        let target = desktop
            .selected_numbered_workspace_id()
            .expect("pinned workspace");
        let view = desktop
            .create_view(false)
            .expect("pinned workspace occupant");
        assert!(desktop.map_view(view));
        assert!(desktop.select_output_named("left"));

        assert_eq!(
            desktop.relative_workspace(CycleDirection::Next, false, true),
            Some(target)
        );
        assert_eq!(
            desktop.relative_workspace_on("left", CycleDirection::Next, false, true),
            Some(target)
        );
        assert!(desktop.preview_workspace_on("left", target).is_none());
    }

    #[test]
    fn first_empty_workspace_stays_on_selected_output_and_counts_minimized() {
        let mut desktop = two_output_desktop();
        desktop.replace_workspace_count(4);
        assert_eq!(desktop.first_empty_workspace(), Some(workspace(1)));
        let first = desktop.create_view(false).expect("first view");
        assert!(desktop.map_view(first));
        assert!(desktop.set_minimized(first, true));
        assert!(!desktop.selected_workspace_is_empty());
        assert_eq!(
            desktop.first_empty_workspace(),
            Some(workspace(3)),
            "workspace 2 is visible on the other output"
        );
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.selected_workspace_is_empty());
        assert_eq!(
            desktop.first_empty_workspace(),
            Some(workspace(3)),
            "the lowest empty target may already be selected"
        );

        let mut per_monitor = per_monitor_desktop();
        let local = per_monitor
            .selected_numbered_workspace_id()
            .expect("local identity");
        assert_eq!(per_monitor.first_empty_workspace(), Some(local));
        let second = per_monitor.create_view(false).expect("per-monitor view");
        assert!(per_monitor.map_view(second));
        let candidate = per_monitor
            .first_empty_workspace()
            .expect("local empty target");
        assert_eq!(candidate.number(), 2);
        assert_eq!(candidate.output(), local.output());
    }

    #[test]
    fn first_empty_workspace_skips_a_hidden_pin_on_another_output() {
        let mut desktop = two_output_desktop();
        desktop.replace_workspace_count(4);
        let config = sweets_config::load_source(
            std::path::Path::new("empty-pin-test.lua"),
            br#"sweets.workspace(3, { monitor = "right" })"#,
        )
        .expect("workspace pin");
        desktop.set_workspace_rules(config.workspace_rules());
        let first = desktop.create_view(false).expect("first view");
        assert!(desktop.map_view(first));
        assert_eq!(desktop.first_empty_workspace(), Some(workspace(4)));
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.selected_output_name(), Some("left"));
    }

    #[test]
    fn switching_uses_unique_visible_workspaces_and_restores_local_focus() {
        let mut desktop = two_output_desktop();
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert_eq!(desktop.workspace_number_for_view(first), Some(1));
        assert!(!desktop.switch_workspace(workspace(1)));

        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(desktop.focused(), None);
        assert!(!desktop.is_visible(first));
        assert!(desktop.stacking_top_to_bottom().all(|id| id != first));

        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(desktop.focused(), Some(first));
        assert!(desktop.is_visible(first));

        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.output_name_for_view(first), Some("left"));
        assert_eq!(desktop.focused(), None);
    }

    #[test]
    fn empty_shared_workspace_follows_selected_output_but_populated_workspace_keeps_home() {
        let mut desktop = three_output_desktop();
        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.selected_output_name(), Some("right"));

        assert!(desktop.switch_workspace(workspace(4)));
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.selected_output_name(), Some("middle"));

        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.selected_output_name(), Some("middle"));

        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.selected_output_name(), Some("middle"));
        assert_eq!(desktop.output_name_for_view(view), Some("middle"));

        assert!(desktop.remove_view(view));
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.selected_output_name(), Some("right"));

        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.switch_workspace(workspace(2)));
        let moved = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(moved));
        assert!(desktop.move_focused_to_workspace(workspace(4), false));
        assert!(desktop.switch_workspace(workspace(3)));
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(desktop.selected_output_name(), Some("middle"));
        assert_eq!(desktop.output_name_for_view(moved), Some("middle"));
    }

    #[test]
    fn moving_views_repairs_source_focus_and_preserves_mode_and_geometry() {
        let mut desktop = two_output_desktop();
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let moved = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(moved));
        assert!(desktop.toggle_focused_floating((400, 300)));
        let floating_geometry = desktop.target(moved);

        assert!(desktop.move_focused_to_workspace(workspace(2), false));
        assert_eq!(desktop.focused(), Some(survivor));
        assert!(desktop.is_visible(moved));
        assert!(desktop.is_floating(moved));
        assert_eq!(
            desktop.target(moved),
            floating_geometry.map(|geometry| {
                LayoutRect::new(
                    (geometry.location.0.saturating_add(800), geometry.location.1),
                    geometry.size,
                )
            })
        );

        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_visible(moved));
        assert!(desktop.is_floating(moved));

        assert!(desktop.move_focused_to_workspace(workspace(3), false));
        assert_eq!(desktop.focused(), None);
        assert!(!desktop.is_visible(moved));
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_floating(moved));
    }

    #[test]
    fn targeted_move_preserves_selection_and_existing_destination_focus() {
        let mut desktop = two_output_desktop();
        assert!(desktop.focus_output(Direction::Right));
        let destination_focus = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(destination_focus));

        assert!(desktop.focus_output(Direction::Left));
        let moved = desktop.create_view(false).unwrap_or(ViewId(0));
        let source_focus = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(moved));
        assert!(desktop.map_view(source_focus));
        assert_eq!(desktop.focused(), Some(source_focus));

        assert!(
            desktop.move_view_to_workspace(
                moved,
                desktop
                    .resolve_view_workspace_move(moved, workspace(2), None)
                    .expect("destination")
            )
        );
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(source_focus));
        assert_eq!(desktop.workspace_number_for_view(moved), Some(2));

        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.focused(), Some(destination_focus));
    }

    #[test]
    fn qualified_move_uses_the_queried_identity_without_following_or_stealing_focus() {
        let mut desktop = per_monitor_desktop();
        let moved = desktop.create_view(false).expect("source");
        desktop.map_view(moved);
        let left_focus = desktop.create_view(false).expect("source peer");
        desktop.map_view(left_focus);
        desktop.focus_output(Direction::Right);
        let right_focus = desktop.create_view(false).expect("destination peer");
        desktop.map_view(right_focus);
        desktop.focus_output(Direction::Left);
        let target = desktop
            .resolve_view_workspace_move(moved, workspace(1), Some("right"))
            .expect("qualified destination");
        assert_eq!(
            Some(target.workspace),
            desktop.workspace_identity(1, Some("right")).expect("query")
        );
        assert!(desktop.move_view_to_workspace(moved, target));
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(left_focus));
        assert_eq!(desktop.output_name_for_view(moved), Some("right"));
        assert!(!desktop.move_view_to_workspace(moved, target));
        desktop.focus_output(Direction::Right);
        assert_eq!(desktop.focused(), Some(right_focus));
    }

    #[test]
    fn qualified_shared_empty_destination_keeps_its_published_owner_and_translates_memory() {
        let mut desktop = two_output_desktop();
        let moved = desktop.create_view(false).expect("source");
        desktop.map_view(moved);
        desktop.toggle_focused_floating((200, 150));
        let before = desktop.target(moved).expect("floating bounds");
        desktop.focus_output(Direction::Right);
        let before_workspaces = desktop.workspace_snapshots();
        assert!(
            desktop
                .resolve_view_workspace_move(moved, workspace(2), Some("left"))
                .is_err()
        );
        assert!(
            desktop
                .resolve_view_workspace_move(moved, workspace(3), Some("missing"))
                .is_err()
        );
        assert_eq!(desktop.workspace_snapshots(), before_workspaces);
        let target = desktop
            .resolve_view_workspace_move(moved, workspace(3), Some("right"))
            .expect("empty workspace owner");
        assert!(desktop.move_view_to_workspace(moved, target));
        assert_eq!(
            desktop.workspace_group_output_name(workspace(3)).as_deref(),
            Some("right")
        );
        assert_eq!(desktop.selected_output_name(), Some("right"));
        desktop.switch_workspace(workspace(3));
        let after = desktop.target(moved).expect("translated bounds");
        assert_eq!(after.size, before.size);
        assert_eq!(after.location, (before.location.0 + 800, before.location.1));
    }

    #[test]
    fn qualified_destination_cannot_bypass_a_workspace_monitor_pin() {
        let mut desktop = per_monitor_desktop();
        let config = sweets_config::load_source(
            std::path::Path::new("pin.lua"),
            br#"sweets.workspace(2, { monitor = "right" })"#,
        )
        .expect("pin config");
        desktop.set_workspace_rules(config.workspace_rules());
        let moved = desktop.create_view(false).expect("source");
        desktop.map_view(moved);
        let before = desktop.workspace_snapshots();
        assert_eq!(
            desktop
                .resolve_view_workspace_move(moved, workspace(2), Some("left"))
                .expect_err("conflicting pin"),
            WorkspaceMoveError::MonitorPin
        );
        assert_eq!(desktop.workspace_snapshots(), before);
        let target = desktop
            .resolve_view_workspace_move(moved, workspace(2), Some("right"))
            .expect("pin owner");
        assert!(desktop.move_view_to_workspace(moved, target));
    }

    #[test]
    fn moving_a_view_can_follow_it_to_visible_and_hidden_workspaces() {
        let mut desktop = two_output_desktop();
        let moved = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(moved));

        assert!(desktop.move_focused_to_workspace(workspace(2), true));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_visible(moved));

        assert!(desktop.move_focused_to_workspace(workspace(3), true));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.workspace_number_for_view(moved), Some(3));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_visible(moved));
    }

    #[test]
    fn moving_into_a_covered_workspace_releases_the_existing_cover() {
        let mut desktop = two_output_desktop();
        assert!(desktop.focus_output(Direction::Right));
        let cover = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(cover));
        assert!(desktop.set_maximized(cover, true));

        assert!(desktop.focus_output(Direction::Left));
        let incoming = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(incoming));
        assert!(desktop.move_focused_to_workspace(workspace(2), false));

        assert!(!desktop.is_maximized(cover));
        assert_eq!(
            desktop
                .workspace(workspace(2).into())
                .and_then(|record| record.focused),
            Some(incoming)
        );
        assert!(desktop.is_visible(cover));
        assert!(desktop.is_visible(incoming));
    }

    #[test]
    fn workspace_metadata_keeps_stable_ids_and_one_output_group() {
        let mut desktop = two_output_desktop();
        let snapshots = desktop.workspace_snapshots();
        assert_eq!(
            snapshots
                .iter()
                .map(|snapshot| snapshot.id.number())
                .collect::<Vec<_>>(),
            (1..=10).collect::<Vec<_>>()
        );
        assert_eq!(
            snapshots
                .iter()
                .filter(|snapshot| snapshot.active)
                .map(|snapshot| snapshot.id.number())
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(
            snapshots
                .iter()
                .all(|snapshot| snapshot.output_name.is_some())
        );

        assert!(desktop.focus_output(Direction::Right));
        let third = desktop
            .workspace_snapshots()
            .into_iter()
            .find(|snapshot| snapshot.id.number() == 3);
        assert_eq!(
            third.and_then(|snapshot| snapshot.output_name),
            Some("right".to_owned())
        );
    }

    #[test]
    fn workspace_count_limits_actions_and_evacuates_disabled_workspaces() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(5)));
        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));

        assert!(desktop.replace_workspace_count(3));
        assert_eq!(desktop.workspace_number_for_view(view), Some(3));
        assert_eq!(
            desktop
                .workspace_snapshots()
                .iter()
                .map(|snapshot| snapshot.id.number())
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(!desktop.switch_workspace(workspace(4)));
        assert!(!desktop.move_focused_to_workspace(workspace(4), false));
        assert!(desktop.workspace_enabled(workspace(3)));
        assert!(!desktop.workspace_enabled(workspace(4)));

        assert!(desktop.replace_workspace_count(5));
        assert_eq!(desktop.workspace_snapshots().len(), 5);
        assert!(desktop.switch_workspace(workspace(5)));
    }

    #[test]
    fn per_monitor_mode_keeps_independent_numbered_workspaces() {
        let mut desktop = per_monitor_desktop();
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(left));

        assert!(desktop.focus_output(Direction::Right));
        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert_eq!(desktop.workspace_number_for_view(left), Some(1));
        assert_eq!(desktop.workspace_number_for_view(right), Some(1));
        let number_one = desktop
            .workspace_snapshots()
            .into_iter()
            .filter(|snapshot| snapshot.id.number() == 1)
            .collect::<Vec<_>>();
        assert_eq!(number_one.len(), 2);
        assert_ne!(number_one[0].protocol_id, number_one[1].protocol_id);
        assert_eq!(
            desktop.workspace_snapshot(1, None),
            Err(WorkspaceSnapshotError::Ambiguous)
        );
        let right_snapshot = desktop
            .workspace_snapshot(1, Some("right"))
            .unwrap_or_else(|error| panic!("right workspace lookup should resolve: {error:?}"))
            .unwrap_or_else(|| panic!("right workspace should exist"));
        assert_eq!(right_snapshot.output_name.as_deref(), Some("right"));
        assert_eq!(
            desktop.workspace_snapshot(1, Some("missing")),
            Err(WorkspaceSnapshotError::OutputNotFound)
        );

        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(!desktop.is_visible(left));
        assert!(desktop.is_visible(right));
        assert_eq!(desktop.output_name_for_view(right), Some("right"));

        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(desktop.focused(), Some(left));
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert!(desktop.is_visible(left));
        assert!(desktop.is_visible(right));
    }

    #[test]
    fn per_monitor_workspace_pin_redirects_switch_and_move_to_its_owner() {
        let mut desktop = DesktopState::new(
            LayoutKind::default(),
            MasterRatio::default(),
            sweets_config::MasterPosition::default(),
            LayoutGaps::default(),
            LayoutBorder::default(),
            sweets_config::WorkspaceMode::PerMonitor,
        );
        let config = sweets_config::load_source(
            std::path::Path::new("workspace-mode-test.lua"),
            br#"sweets.workspace(2, { monitor = "right" })"#,
        )
        .unwrap_or_else(|error| panic!("workspace pin should load: {error}"));
        desktop.set_workspace_rules(config.workspace_rules());
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);

        let view = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(view));
        assert!(desktop.move_focused_to_workspace(workspace(2), false));
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert_eq!(desktop.focused(), Some(view));

        desktop.sync_outputs(vec![OutputDescriptor::test(
            "left",
            LayoutRect::new((0, 0), (800, 600)),
        )]);
        assert_eq!(desktop.output_name_for_view(view), Some("left"));
        assert_eq!(desktop.focused(), Some(view));

        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        assert_eq!(desktop.output_name_for_view(view), Some("right"));
        assert_eq!(desktop.focused(), Some(view));
    }

    #[test]
    fn per_monitor_pin_hides_and_redirects_the_peer_workspace() {
        let mut desktop = two_output_desktop();
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        let owners = |desktop: &DesktopState| {
            let mut owners = desktop
                .workspace_snapshots()
                .into_iter()
                .filter(|workspace| workspace.id.number() == 2)
                .filter_map(|workspace| workspace.output_name)
                .collect::<Vec<_>>();
            owners.sort();
            owners
        };
        assert_eq!(owners(&desktop), ["left", "right"]);
        let peer = desktop
            .workspace_identity(2, Some("right"))
            .expect("right output")
            .expect("right workspace 2");
        assert!(desktop.switch_workspace(peer));
        assert_eq!(desktop.workspace_on_output("right"), Some(peer));
        assert!(
            desktop.switch_workspace(WorkspaceId::for_output(1, peer.output().expect("scoped")))
        );

        let config = sweets_config::load_source(
            std::path::Path::new("workspace-pin-test.lua"),
            br#"sweets.workspace(2, { monitor = "left" })"#,
        )
        .expect("workspace pin should load");
        assert!(desktop.replace_workspace_rules(config.workspace_rules()));
        assert_eq!(owners(&desktop), ["left"]);
        assert!(
            desktop
                .workspace_snapshot(2, None)
                .is_ok_and(|found| found.is_some())
        );
        assert!(
            desktop
                .workspace_snapshot(2, Some("right"))
                .is_ok_and(|found| found.is_none())
        );

        // the remembered previous workspace still names the right output
        assert!(desktop.select_output_named("right"));
        assert_eq!(desktop.previous_workspace_of_selected_output(), Some(peer));
        assert_eq!(
            desktop.launch_workspace(2),
            desktop.workspace_on_output("left")
        );
        assert!(desktop.switch_workspace(peer));
        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_ne!(desktop.workspace_on_output("right"), Some(peer));

        desktop.sync_outputs(vec![OutputDescriptor::test(
            "right",
            LayoutRect::new((0, 0), (1000, 700)),
        )]);
        assert_eq!(owners(&desktop), ["right"]);
    }

    #[test]
    fn workspace_mode_reload_preserves_views_and_changes_number_resolution() {
        let mut desktop = two_output_desktop();
        let left = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(left));
        assert!(desktop.toggle_focused_floating((400, 300)));
        let left_geometry = desktop.target(left);

        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor));
        assert!(desktop.focus_output(Direction::Right));
        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(desktop.selected_output_name(), Some("right"));
        assert!(desktop.is_visible(left));

        let right = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(right));
        assert!(desktop.replace_workspace_mode(sweets_config::WorkspaceMode::Shared));
        assert_eq!(desktop.workspace_number_for_view(left), Some(1));
        assert_eq!(desktop.workspace_number_for_view(right), Some(1));
        assert_eq!(desktop.output_name_for_view(left), Some("right"));
        assert_eq!(desktop.output_name_for_view(right), Some("right"));
        assert_eq!(
            desktop.target(left),
            left_geometry.map(|geometry| {
                LayoutRect::new(
                    (geometry.location.0.saturating_add(800), geometry.location.1),
                    geometry.size,
                )
            })
        );
        assert_eq!(desktop.workspace_snapshots().len(), 10);
    }

    fn previous(desktop: &DesktopState) -> Option<u8> {
        desktop
            .previous_workspace_of_selected_output()
            .map(WorkspaceId::number)
    }

    #[test]
    fn a_switch_records_the_displaced_workspace_and_toggles_back() {
        let mut desktop = two_output_desktop();
        assert_eq!(previous(&desktop), None);
        assert!(desktop.selected_output_shows(workspace(1)));

        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(previous(&desktop), Some(1));
        assert!(desktop.selected_output_shows(workspace(3)));
        assert!(!desktop.selected_output_shows(workspace(1)));

        assert!(desktop.switch_workspace(workspace(1)));
        assert_eq!(previous(&desktop), Some(3));
        assert!(desktop.selected_output_shows(workspace(1)));
    }

    #[test]
    fn a_workspace_shown_on_another_output_is_not_a_trigger() {
        let mut desktop = two_output_desktop();
        assert!(!desktop.selected_output_shows(workspace(2)));
        assert!(desktop.switch_workspace(workspace(2)));
        assert!(desktop.selected_output_shows(workspace(2)));
        assert_eq!(previous(&desktop), None);
    }

    #[test]
    fn each_output_remembers_its_own_previous_workspace() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(previous(&desktop), Some(1));

        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(previous(&desktop), None);
        assert!(desktop.switch_workspace(workspace(4)));
        assert_eq!(previous(&desktop), Some(2));

        assert!(desktop.focus_output(Direction::Left));
        assert_eq!(previous(&desktop), Some(1));
    }

    #[test]
    fn a_disabled_workspace_is_never_shown_by_the_selected_output() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(9)));
        assert!(desktop.selected_output_shows(workspace(9)));
        desktop.replace_workspace_count(4);
        assert!(!desktop.selected_output_shows(workspace(9)));
    }

    #[test]
    fn a_workspace_count_change_forgets_the_memory() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(previous(&desktop), Some(1));
        desktop.replace_workspace_count(5);
        assert_eq!(previous(&desktop), None);
    }

    #[test]
    fn a_workspace_mode_change_forgets_the_memory() {
        let mut desktop = two_output_desktop();
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(previous(&desktop), Some(1));
        desktop.replace_workspace_mode(sweets_config::WorkspaceMode::PerMonitor);
        assert_eq!(previous(&desktop), None);
    }

    #[test]
    fn a_shared_swap_moves_both_workspaces_and_remembered_floating_geometry() {
        let mut desktop = two_output_desktop();
        let left = desktop.create_view(false).expect("left view");
        assert!(desktop.map_view(left));
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert!(desktop.toggle_focused_floating((400, 300)));
        let remembered = desktop
            .view(left)
            .and_then(|view| view.floating_geometry)
            .expect("remembered floating rectangle");

        assert!(desktop.focus_output(Direction::Right));
        let right = desktop.create_view(false).expect("right view");
        assert!(desktop.map_view(right));
        assert!(desktop.focus_output(Direction::Left));
        assert!(desktop.can_swap_visible_workspace(workspace(2)));
        assert!(desktop.swap_visible_workspace(workspace(2)));

        assert_eq!(desktop.selected_output_name(), Some("left"));
        assert_eq!(desktop.workspace_on_output("left"), Some(workspace(2)));
        assert_eq!(desktop.workspace_on_output("right"), Some(workspace(1)));
        assert_eq!(desktop.output_name_for_view(left), Some("right"));
        assert_eq!(desktop.output_name_for_view(right), Some("left"));
        assert_eq!(desktop.focused(), Some(right));
        assert_eq!(previous(&desktop), Some(1));
        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(previous(&desktop), Some(2));
        assert_eq!(
            desktop.view(left).and_then(|view| view.floating_geometry),
            Some(LayoutRect::new(
                (remembered.location.0 + 800, remembered.location.1),
                remembered.size,
            ))
        );
    }

    #[test]
    fn a_swap_carries_pinned_windows_without_moving_their_output_geometry() {
        let mut desktop = two_output_desktop();
        let pinned = desktop.create_view(false).expect("pinned view");
        assert!(desktop.map_view(pinned));
        assert!(desktop.toggle_focused_floating((400, 300)));
        assert_eq!(
            desktop.set_view_pinned(pinned, true),
            crate::desktop::pin::PinOutcome::Pinned
        );
        let original = desktop.target(pinned);
        assert!(desktop.swap_workspace_with_adjacent_output(Direction::Right));
        assert_eq!(desktop.output_name_for_view(pinned), Some("left"));
        assert_eq!(
            desktop.workspace_for_view(pinned),
            Some(workspace(2).into())
        );
        assert_eq!(desktop.target(pinned), original);
    }

    #[test]
    fn a_floating_window_reaches_its_new_outputs_work_area() {
        let mut desktop = two_output_desktop();
        let floating = desktop.create_view(false).expect("floating view");
        assert!(desktop.map_view(floating));
        assert!(desktop.toggle_focused_floating((400, 300)));
        let original = desktop.target(floating).expect("floating target");
        assert!(desktop.swap_workspace_with_cycled_output(CycleDirection::Next));
        assert_eq!(desktop.output_name_for_view(floating), Some("right"));
        assert_eq!(
            desktop.target(floating),
            Some(LayoutRect::new(
                (original.location.0 + 800, original.location.1),
                original.size,
            ))
        );
    }

    #[test]
    fn pinned_workspaces_and_per_monitor_identities_refuse_exchange() {
        let config = sweets_config::load_source(
            std::path::Path::new("workspace-swap-test.lua"),
            br#"sweets.workspace(1, { monitor = "left" })"#,
        )
        .expect("workspace pin");
        let mut desktop = two_output_desktop();
        desktop.replace_workspace_rules(config.workspace_rules());
        assert!(desktop.can_swap_visible_workspace(workspace(2)));
        assert!(!desktop.swap_visible_workspace(workspace(2)));
        assert_eq!(desktop.workspace_on_output("left"), Some(workspace(1)));
        assert_eq!(desktop.workspace_on_output("right"), Some(workspace(2)));

        let target_pin = sweets_config::load_source(
            std::path::Path::new("workspace-swap-target.lua"),
            br#"sweets.workspace(2, { monitor = "right" })"#,
        )
        .expect("target pin");
        desktop.replace_workspace_rules(target_pin.workspace_rules());
        assert!(!desktop.can_swap_visible_workspace(workspace(2)));
        assert!(desktop.switch_workspace(workspace(2)));
        assert_eq!(desktop.selected_output_name(), Some("right"));

        let mut per_monitor = per_monitor_desktop();
        assert!(!per_monitor.swap_workspace_with_adjacent_output(Direction::Right));
        assert!(!per_monitor.swap_workspace_with_cycled_output(CycleDirection::Next));
    }

    #[test]
    fn selected_special_overlay_refuses_workspace_exchange() {
        let mut desktop = two_output_desktop();
        assert!(desktop.toggle_special_workspace(&sweets_config::SpecialName::default()));
        assert!(!desktop.swap_visible_workspace(workspace(2)));
        assert!(!desktop.swap_workspace_with_adjacent_output(Direction::Right));
        assert_eq!(desktop.workspace_on_output("left"), Some(workspace(1)));
        assert_eq!(desktop.workspace_on_output("right"), Some(workspace(2)));
    }
}
