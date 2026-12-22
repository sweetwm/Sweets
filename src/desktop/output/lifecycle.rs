use super::center;
use crate::{
    desktop::{
        DesktopState, OutputDescriptor, OutputId, OutputMemory, OutputRecord, ViewId, WorkspaceId,
        WorkspaceRef,
    },
    layout::LayoutRect,
};

use super::work_area::translated_work_area;

impl DesktopState {
    pub(crate) fn replace_workspace_count(&mut self, count: u8) -> bool {
        debug_assert!((1..=sweets_config::WORKSPACE_COUNT_MAX).contains(&count));
        if self.workspace_count == count {
            return false;
        }
        self.forget_previous_workspaces();
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            return self.replace_per_monitor_workspace_count(count);
        }

        let previous_selected = self.selected_numbered_workspace_id();
        let selected_was_disabled =
            previous_selected.is_some_and(|workspace| workspace.number() > count);
        let target = WorkspaceId::shared(count);

        let shrinking = count < self.workspace_count;
        self.workspace_count = count;
        for memory in &mut self.output_memory {
            if memory
                .workspace
                .is_some_and(|workspace| workspace.number() > count)
            {
                memory.workspace = None;
            }
        }

        let fallback_output = self
            .selected_output
            .filter(|_| selected_was_disabled)
            .or_else(|| {
                self.outputs
                    .iter()
                    .find(|output| {
                        output
                            .workspace
                            .is_some_and(|workspace| workspace.number() > count)
                    })
                    .map(|output| output.id)
            });
        let hidden_fullscreen_owners = self.hidden_fullscreen_owners();
        let mut outputs = std::mem::take(&mut self.outputs);
        for output in &mut outputs {
            if output
                .workspace
                .is_some_and(|workspace| workspace.number() > count)
            {
                output.workspace = None;
            }
        }
        if !outputs
            .iter()
            .any(|output| output.workspace == Some(target))
            && let Some(output) = fallback_output
            && let Some(record) = outputs.iter_mut().find(|record| record.id == output)
        {
            record.workspace = Some(target);
        }

        let selected_workspace = if selected_was_disabled {
            Some(target)
        } else {
            previous_selected.filter(|workspace| self.workspace_enabled(*workspace))
        };
        let selected_workspace = self.reconcile_workspace_pins(&mut outputs, selected_workspace);
        self.fill_unassigned_outputs(&mut outputs);
        self.restore_selected_workspace(&outputs, selected_workspace);
        if shrinking {
            // Settle the survivor's old frame before joining views from other frames.
            if let Some(output) = outputs
                .iter()
                .find(|output| output.workspace == Some(target))
            {
                self.relocate_workspace(target, output.work_area, None);
            }
            self.evacuate_disabled_shared_workspaces(target, previous_selected);
        }
        self.finish_output_transition(outputs, &hidden_fullscreen_owners);
        true
    }

    fn evacuate_disabled_shared_workspaces(
        &mut self,
        target: WorkspaceId,
        previous_selected: Option<WorkspaceId>,
    ) {
        use super::super::ViewPresentation;

        let disabled = self
            .workspaces
            .iter()
            .filter_map(|workspace| workspace.id.numbered())
            .filter(|source| source.number() > target.number())
            .collect::<Vec<_>>();
        let mut target_bounds = self
            .workspace(target.into())
            .and_then(|record| record.last_bounds);
        let mut tiled = Vec::new();
        let mut floating = Vec::new();
        let mut migrated_focus = None;

        for source in disabled {
            let Some(workspace) = self.workspace_mut(source.into()) else {
                continue;
            };
            tiled.append(&mut workspace.tiled_order);
            floating.append(&mut workspace.floating_stack);
            let focused = workspace.focused.take();
            if previous_selected == Some(source) || migrated_focus.is_none() {
                migrated_focus = focused;
            }
            let source_bounds = workspace.last_bounds;
            target_bounds = target_bounds.or(source_bounds);
            for view in self
                .views
                .iter_mut()
                .filter(|view| view.workspace == source.into())
            {
                if let Some(bounds) = target_bounds {
                    view.relocate_floating_geometry(source_bounds.unwrap_or(bounds), bounds);
                }
                view.workspace = target.into();
                if matches!(
                    view.presentation,
                    ViewPresentation::Maximized | ViewPresentation::Fullscreen
                ) {
                    view.presentation = ViewPresentation::Normal;
                }
            }
        }

        if let Some(workspace) = self.workspace_mut(target.into()) {
            workspace.last_bounds = target_bounds;
            workspace.tiled_order.extend(tiled);
            workspace.floating_stack.extend(floating);
            if previous_selected.is_some_and(|previous| previous.number() > target.number()) {
                workspace.focused = migrated_focus.or(workspace.focused);
            }
        }
    }

    pub(crate) fn sync_outputs(&mut self, active: Vec<OutputDescriptor>) {
        let hidden_fullscreen_owners = self.hidden_fullscreen_owners();
        let previous = std::mem::take(&mut self.outputs);
        self.remember_output_assignments(&previous);
        let selected_workspace = self.selected_workspace_from(&previous);
        let selected_bounds = self.selected_bounds_from(&previous);

        let mut outputs = active
            .into_iter()
            .map(|descriptor| self.output_record(descriptor, &previous))
            .collect::<Vec<_>>();
        self.ensure_per_monitor_workspaces(&outputs);
        self.restore_reconnected_assignments(&mut outputs, &previous);

        let selected_exists = self
            .selected_output
            .is_some_and(|selected| outputs.iter().any(|output| output.id == selected));
        if !selected_exists {
            let selected =
                self.migrate_selected_workspace(&mut outputs, selected_workspace, selected_bounds);
            self.set_selected_output(selected);
        }
        let selected_workspace = self.reconcile_workspace_pins(&mut outputs, selected_workspace);
        self.fill_unassigned_outputs(&mut outputs);
        self.restore_selected_workspace(&outputs, selected_workspace);

        self.finish_output_transition(outputs, &hidden_fullscreen_owners);
    }

    pub(crate) fn replace_workspace_rules(
        &mut self,
        rules: &[sweets_config::WorkspaceRule],
    ) -> bool {
        let next = super::workspace_pin::workspace_pins(rules);
        if self.workspace_pins == next {
            return false;
        }
        let before = self.output_policy_snapshot();
        let selected_workspace = self.selected_numbered_workspace_id();
        let hidden_fullscreen_owners = self.hidden_fullscreen_owners();
        self.workspace_pins = next;
        let mut outputs = std::mem::take(&mut self.outputs);
        let selected_workspace = self.reconcile_workspace_pins(&mut outputs, selected_workspace);
        self.fill_unassigned_outputs(&mut outputs);
        self.restore_selected_workspace(&outputs, selected_workspace);
        self.finish_output_transition(outputs, &hidden_fullscreen_owners);
        before != self.output_policy_snapshot()
    }

    pub(in crate::desktop) fn relocate_workspace(
        &mut self,
        workspace_id: WorkspaceId,
        bounds: LayoutRect,
        home_output: Option<OutputId>,
    ) {
        let old_bounds = self
            .workspace(workspace_id.into())
            .and_then(|workspace| workspace.last_bounds);
        if let Some(old_bounds) = old_bounds {
            for view in self
                .views
                .iter_mut()
                .filter(|view| view.workspace == WorkspaceRef::from(workspace_id))
            {
                view.relocate_floating_geometry(old_bounds, bounds);
            }
        }
        if let Some(workspace) = self.workspace_mut(workspace_id.into()) {
            workspace.last_bounds = Some(bounds);
            if let Some(home_output) = home_output {
                workspace.home_output = Some(home_output);
            }
        }
    }

    fn output_record(
        &mut self,
        descriptor: OutputDescriptor,
        previous: &[OutputRecord],
    ) -> OutputRecord {
        let previous_output = previous
            .iter()
            .find(|output| output.identity == descriptor.identity);
        let memory = self
            .output_memory
            .iter()
            .find(|memory| memory.identity == descriptor.identity);
        let id = previous_output
            .map(|output| output.id)
            .or_else(|| memory.map(|memory| memory.id))
            .unwrap_or_else(|| {
                self.allocate_output_id(descriptor.identity.clone(), descriptor.name.clone())
            });
        let work_area_source = previous_output
            .map(|output| translated_work_area(output, descriptor.bounds))
            .unwrap_or(descriptor.bounds);
        let work_area = self
            .struts_for_output(&descriptor.name)
            .inset(work_area_source);
        OutputRecord {
            id,
            identity: descriptor.identity,
            name: descriptor.name,
            monitor_identity: descriptor.monitor_identity,
            bounds: descriptor.bounds,
            work_area_source,
            work_area,
            workspace: previous_output.and_then(|output| output.workspace),
            previous_workspace: previous_output.and_then(|output| output.previous_workspace),
        }
    }

    pub(super) fn ensure_per_monitor_workspaces(&mut self, outputs: &[OutputRecord]) {
        if self.workspace_mode != sweets_config::WorkspaceMode::PerMonitor {
            return;
        }
        if let Some(fallback) = self
            .selected_output
            .filter(|selected| outputs.iter().any(|output| output.id == *selected))
            .or_else(|| outputs.first().map(|output| output.id))
        {
            let unscoped = self
                .workspaces
                .iter()
                .filter_map(|workspace| workspace.id.numbered())
                .filter(|workspace| workspace.output().is_none())
                .collect::<Vec<_>>();
            for workspace in unscoped {
                self.rename_workspace(
                    workspace,
                    WorkspaceId::for_output(workspace.number(), fallback),
                );
            }
        }
        for output in outputs {
            for number in 1..=sweets_config::WORKSPACE_COUNT_MAX {
                let id = WorkspaceId::for_output(number, output.id);
                if self.workspace(id.into()).is_some() {
                    continue;
                }
                let mut workspace =
                    self.new_configured_workspace(id.into(), Some(output.work_area));
                workspace.home_output = Some(output.id);
                workspace.last_bounds = Some(output.work_area);
                self.workspaces.push(workspace);
            }
        }
    }

    fn restore_reconnected_assignments(
        &self,
        outputs: &mut [OutputRecord],
        previous: &[OutputRecord],
    ) {
        for index in 0..outputs.len() {
            let output = &outputs[index];
            if previous.iter().any(|previous| previous.id == output.id) {
                continue;
            }
            let remembered = self
                .output_memory
                .iter()
                .find(|memory| memory.id == output.id)
                .and_then(|memory| memory.workspace)
                .filter(|workspace| self.workspace_enabled(*workspace));
            let Some(remembered) = remembered else {
                continue;
            };
            for other in outputs.iter_mut() {
                if other.workspace == Some(remembered) {
                    other.workspace = None;
                }
            }
            outputs[index].workspace = Some(remembered);
        }
    }

    fn migrate_selected_workspace(
        &mut self,
        outputs: &mut [OutputRecord],
        workspace: Option<WorkspaceId>,
        old_bounds: Option<LayoutRect>,
    ) -> Option<OutputId> {
        // one-shot: taking the name means a later repair keeps whatever the
        // user has selected since, rather than jumping back
        let requested = self
            .startup_focus_output
            .take()
            .and_then(|name| outputs.iter().position(|output| output.name == name));
        let target = requested.or_else(|| nearest_output(outputs, old_bounds))?;
        if let Some(workspace) = workspace {
            for output in outputs.iter_mut() {
                if output.workspace == Some(workspace) {
                    output.workspace = None;
                }
            }
            outputs[target].workspace = Some(workspace);
        }
        Some(outputs[target].id)
    }

    pub(super) fn restore_selected_workspace(
        &mut self,
        outputs: &[OutputRecord],
        selected_workspace: Option<WorkspaceId>,
    ) {
        if let Some(output) = selected_workspace.and_then(|workspace| {
            outputs
                .iter()
                .find(|output| output.workspace == Some(workspace))
                .map(|output| output.id)
        }) {
            self.set_selected_output(Some(output));
        } else if self
            .selected_output
            .is_some_and(|selected| !outputs.iter().any(|output| output.id == selected))
        {
            self.set_selected_output(outputs.first().map(|output| output.id));
        }
    }

    pub(super) fn hidden_fullscreen_owners(&self) -> Vec<(ViewId, OutputId)> {
        self.workspaces
            .iter()
            .map(|workspace| workspace.id)
            .filter(|workspace| self.output_id_for_workspace(*workspace).is_none())
            .filter_map(|workspace| self.fullscreen_owner(workspace))
            .collect()
    }

    fn fullscreen_owner(&self, workspace: WorkspaceRef) -> Option<(ViewId, OutputId)> {
        let view = self
            .cover_for_workspace(workspace)
            .filter(|view| self.is_fullscreen(*view))?;
        let owner = self.numbered_workspace_owner(workspace.numbered()?)?;
        Some((view, owner))
    }

    pub(super) fn finish_output_transition(
        &mut self,
        outputs: Vec<OutputRecord>,
        hidden_fullscreen_owners: &[(ViewId, OutputId)],
    ) {
        for output in &outputs {
            if let Some(workspace) = output.workspace {
                let set_home = self
                    .workspace(workspace.into())
                    .is_some_and(|workspace| workspace.home_output.is_none());
                self.relocate_workspace(workspace, output.work_area, set_home.then_some(output.id));
            }
        }
        self.outputs = outputs;
        self.repair_special_output();
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            let connected = self
                .outputs
                .iter()
                .map(|output| output.id)
                .collect::<Vec<_>>();
            self.workspaces.retain(|workspace| {
                workspace
                    .id
                    .numbered()
                    .and_then(WorkspaceId::output)
                    .is_none_or(|output| connected.contains(&output))
                    || self.views.iter().any(|view| view.workspace == workspace.id)
            });
        }
        let covers_to_exit = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .filter(|workspace| self.output_id_for_workspace(*workspace).is_none())
            // fallback assignment must not make an orphaned fullscreen look retained
            .filter(|workspace| {
                self.fullscreen_owner(*workspace)
                    .is_none_or(|owner| !hidden_fullscreen_owners.contains(&owner))
            })
            .collect::<Vec<_>>();
        for workspace in covers_to_exit {
            self.exit_cover(workspace);
        }
        self.remember_output_assignments_from_active();
        self.carry_pinned_views();
        self.retile_all();
        self.repair_focus();
    }

    fn output_policy_snapshot(&self) -> (Option<OutputId>, Vec<(OutputId, Option<WorkspaceId>)>) {
        (
            self.selected_output,
            self.outputs
                .iter()
                .map(|output| (output.id, output.workspace))
                .collect(),
        )
    }

    fn remember_output_assignments(&mut self, outputs: &[OutputRecord]) {
        for output in outputs {
            if !self.assignment_belongs_to_output(output.id, output.workspace) {
                continue;
            }
            if let Some(memory) = self
                .output_memory
                .iter_mut()
                .find(|memory| memory.id == output.id)
            {
                memory.workspace = output.workspace;
            }
        }
    }

    pub(in crate::desktop) fn remember_output_assignments_from_active(&mut self) {
        self.hide_stale_scratchpads();
        let assignments = self
            .outputs
            .iter()
            .map(|output| (output.id, output.workspace))
            .filter(|(id, workspace)| self.assignment_belongs_to_output(*id, *workspace))
            .collect::<Vec<_>>();
        for (id, workspace) in assignments {
            if let Some(memory) = self.output_memory.iter_mut().find(|memory| memory.id == id) {
                memory.workspace = workspace;
            }
        }
    }

    fn assignment_belongs_to_output(
        &self,
        output: OutputId,
        workspace: Option<WorkspaceId>,
    ) -> bool {
        if self.workspace_mode == sweets_config::WorkspaceMode::PerMonitor {
            return workspace.is_none_or(|workspace| {
                self.workspace_enabled(workspace) && workspace.output() == Some(output)
            });
        }
        workspace.is_none_or(|workspace| {
            self.workspace_enabled(workspace)
                && self
                    .workspace(workspace.into())
                    .is_none_or(|workspace| workspace.home_output == Some(output))
        })
    }

    fn selected_workspace_from(&self, previous: &[OutputRecord]) -> Option<WorkspaceId> {
        let selected = self.selected_output?;
        previous
            .iter()
            .find(|output| output.id == selected)
            .and_then(|output| output.workspace)
    }

    fn selected_bounds_from(&self, previous: &[OutputRecord]) -> Option<LayoutRect> {
        let selected = self.selected_output?;
        previous
            .iter()
            .find(|output| output.id == selected)
            .map(|output| output.bounds)
    }

    fn allocate_output_id(
        &mut self,
        identity: crate::desktop::OutputIdentity,
        name: String,
    ) -> OutputId {
        let id = OutputId(self.next_output_id);
        self.next_output_id = self.next_output_id.saturating_add(1);
        self.output_memory.push(OutputMemory {
            id,
            identity,
            name,
            workspace: None,
        });
        id
    }
}

pub(super) fn nearest_output(
    outputs: &[OutputRecord],
    old_bounds: Option<LayoutRect>,
) -> Option<usize> {
    let old_center = old_bounds.map(center);
    outputs
        .iter()
        .enumerate()
        .min_by_key(|(_, output)| {
            let distance = old_center.map_or(0, |old| {
                let candidate = center(output.bounds);
                old.0
                    .abs_diff(candidate.0)
                    .saturating_add(old.1.abs_diff(candidate.1))
            });
            (distance, output.bounds.location, output.id.0)
        })
        .map(|(index, _)| index)
}
