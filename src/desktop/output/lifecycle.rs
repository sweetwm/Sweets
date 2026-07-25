use std::collections::HashSet;

use super::center;
use crate::{
    desktop::{
        DesktopState, OutputDescriptor, OutputId, OutputMemory, OutputRecord, ViewMode,
        WorkspaceId, floating,
    },
    layout::LayoutRect,
};

impl DesktopState {
    pub(crate) fn sync_outputs(&mut self, active: Vec<OutputDescriptor>) {
        let previous = std::mem::take(&mut self.outputs);
        self.remember_output_assignments(&previous);
        let selected_workspace = self.selected_workspace_from(&previous);
        let selected_bounds = self.selected_bounds_from(&previous);

        let mut outputs = active
            .into_iter()
            .map(|descriptor| self.output_record(descriptor, &previous))
            .collect::<Vec<_>>();
        self.restore_reconnected_assignments(&mut outputs, &previous);

        let selected_exists = self
            .selected_output
            .is_some_and(|selected| outputs.iter().any(|output| output.id == selected));
        if !selected_exists {
            self.selected_output =
                self.migrate_selected_workspace(&mut outputs, selected_workspace, selected_bounds);
        }
        self.fill_unassigned_outputs(&mut outputs);

        for output in &outputs {
            if let Some(workspace) = output.workspace {
                let set_home = self
                    .workspace(workspace)
                    .is_some_and(|workspace| workspace.home_output.is_none());
                self.relocate_workspace(workspace, output.bounds, set_home.then_some(output.id));
            }
        }
        self.outputs = outputs;
        self.remember_output_assignments_from_active();
        self.retile_all();
        self.repair_focus();
    }

    pub(in crate::desktop) fn relocate_workspace(
        &mut self,
        workspace_id: WorkspaceId,
        bounds: LayoutRect,
        home_output: Option<OutputId>,
    ) {
        let old_bounds = self
            .workspace(workspace_id)
            .and_then(|workspace| workspace.last_bounds);
        if let Some(old_bounds) = old_bounds {
            for view in self
                .views
                .iter_mut()
                .filter(|view| view.workspace == workspace_id)
                .filter(|view| view.mode == ViewMode::Floating)
            {
                let Some(geometry) = view.floating_geometry else {
                    continue;
                };
                let translated = LayoutRect::new(
                    (
                        bounds.location.0.saturating_add(
                            geometry.location.0.saturating_sub(old_bounds.location.0),
                        ),
                        bounds.location.1.saturating_add(
                            geometry.location.1.saturating_sub(old_bounds.location.1),
                        ),
                    ),
                    geometry.size,
                );
                view.floating_geometry = Some(floating::clamp_recoverable(translated, bounds));
            }
        }
        if let Some(workspace) = self.workspace_mut(workspace_id) {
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
            .unwrap_or_else(|| self.allocate_output_id(descriptor.identity.clone()));
        OutputRecord {
            id,
            identity: descriptor.identity,
            name: descriptor.name,
            bounds: descriptor.bounds,
            workspace: previous_output.and_then(|output| output.workspace),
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
                .and_then(|memory| memory.workspace);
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
        &self,
        outputs: &mut [OutputRecord],
        workspace: Option<WorkspaceId>,
        old_bounds: Option<LayoutRect>,
    ) -> Option<OutputId> {
        let target = nearest_output(outputs, old_bounds)?;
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

    fn fill_unassigned_outputs(&self, outputs: &mut [OutputRecord]) {
        let mut assigned = outputs
            .iter()
            .filter_map(|output| output.workspace)
            .collect::<HashSet<_>>();
        for output in outputs
            .iter_mut()
            .filter(|output| output.workspace.is_none())
        {
            output.workspace = self
                .workspaces
                .iter()
                .find(|workspace| {
                    workspace.home_output == Some(output.id) && !assigned.contains(&workspace.id)
                })
                .or_else(|| {
                    self.workspaces.iter().find(|workspace| {
                        workspace.home_output.is_none() && !assigned.contains(&workspace.id)
                    })
                })
                .or_else(|| {
                    self.workspaces
                        .iter()
                        .find(|workspace| !assigned.contains(&workspace.id))
                })
                .map(|workspace| workspace.id);
            if let Some(workspace) = output.workspace {
                assigned.insert(workspace);
            }
        }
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
        workspace.is_none_or(|workspace| {
            self.workspace(workspace)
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

    fn allocate_output_id(&mut self, identity: crate::desktop::OutputIdentity) -> OutputId {
        let id = OutputId(self.next_output_id);
        self.next_output_id = self.next_output_id.saturating_add(1);
        self.output_memory.push(OutputMemory {
            id,
            identity,
            workspace: None,
        });
        id
    }
}

fn nearest_output(outputs: &[OutputRecord], old_bounds: Option<LayoutRect>) -> Option<usize> {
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
