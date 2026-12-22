use crate::desktop::{DesktopState, ViewId, ViewPresentation, WorkspaceId, WorkspaceRef};

impl DesktopState {
    pub(super) fn replace_per_monitor_workspace_count(&mut self, count: u8) -> bool {
        let hidden_fullscreen_owners = self.hidden_fullscreen_owners();
        let previous_selected = self.selected_numbered_workspace_id();
        if count < self.workspace_count {
            let focused = self.focused();
            let disabled = self
                .workspaces
                .iter()
                .filter_map(|workspace| workspace.id.numbered())
                .filter(|workspace| workspace.number() > count)
                .collect::<Vec<_>>();
            for source in disabled {
                let Some(output) = source.output() else {
                    continue;
                };
                let target = WorkspaceId::for_output(count, output);
                self.evacuate_workspace(source, target);
                if previous_selected == Some(source)
                    && let Some(focused) = focused
                    && self.workspace_for_view(focused) == Some(target.into())
                    && self.participates_in_layout(focused)
                    && let Some(workspace) = self.workspace_mut(target.into())
                {
                    workspace.focused = Some(focused);
                }
            }
        }
        self.workspace_count = count;

        let selected_workspace = previous_selected.map(|workspace| {
            if workspace.number() > count {
                workspace
                    .output()
                    .map(|output| WorkspaceId::for_output(count, output))
                    .unwrap_or(workspace)
            } else {
                workspace
            }
        });
        let mut outputs = std::mem::take(&mut self.outputs);
        for output in &mut outputs {
            if output
                .workspace
                .is_some_and(|workspace| workspace.number() > count)
            {
                output.workspace = Some(WorkspaceId::for_output(count, output.id));
            }
        }
        let selected_workspace = self.reconcile_workspace_pins(&mut outputs, selected_workspace);
        self.fill_unassigned_outputs(&mut outputs);
        self.restore_selected_workspace(&outputs, selected_workspace);
        self.finish_output_transition(outputs, &hidden_fullscreen_owners);
        true
    }

    pub(crate) fn replace_workspace_mode(&mut self, mode: sweets_config::WorkspaceMode) -> bool {
        if self.workspace_mode == mode {
            return false;
        }
        let hidden_fullscreen_owners = self.hidden_fullscreen_owners();
        match mode {
            sweets_config::WorkspaceMode::Shared => self.convert_to_shared_workspaces(),
            sweets_config::WorkspaceMode::PerMonitor => self.convert_to_per_monitor_workspaces(),
        }
        self.workspace_mode = mode;
        self.forget_previous_workspaces();

        let selected_workspace = self.selected_numbered_workspace_id();
        let mut outputs = std::mem::take(&mut self.outputs);
        self.ensure_per_monitor_workspaces(&outputs);
        let selected_workspace = self.reconcile_workspace_pins(&mut outputs, selected_workspace);
        self.fill_unassigned_outputs(&mut outputs);
        self.restore_selected_workspace(&outputs, selected_workspace);
        self.finish_output_transition(outputs, &hidden_fullscreen_owners);
        true
    }

    fn convert_to_per_monitor_workspaces(&mut self) {
        let fallback = self
            .selected_output
            .or_else(|| self.outputs.first().map(|output| output.id));
        let shared = self
            .workspaces
            .iter()
            .filter_map(|workspace| workspace.id.numbered())
            .filter(|workspace| workspace.output().is_none())
            .collect::<Vec<_>>();
        for old in shared {
            let owner = self
                .outputs
                .iter()
                .find(|output| output.workspace == Some(old))
                .map(|output| output.id)
                .or_else(|| {
                    self.workspace(old.into())
                        .and_then(|workspace| workspace.home_output)
                        .filter(|home| self.outputs.iter().any(|output| output.id == *home))
                })
                .or(fallback);
            let Some(owner) = owner else {
                continue;
            };
            self.rename_workspace(old, WorkspaceId::for_output(old.number(), owner));
        }
    }

    fn convert_to_shared_workspaces(&mut self) {
        for number in 1..=sweets_config::WORKSPACE_COUNT_MAX {
            let candidates = self
                .workspaces
                .iter()
                .filter_map(|workspace| workspace.id.numbered())
                .filter(|workspace| workspace.number() == number)
                .collect::<Vec<_>>();
            if candidates.is_empty() {
                self.workspaces
                    .push(self.new_configured_workspace(WorkspaceId::shared(number).into(), None));
                continue;
            }
            let Some(fallback_primary) = candidates.first().copied() else {
                continue;
            };
            let primary = self
                .selected_output
                .and_then(|selected| {
                    self.outputs
                        .iter()
                        .find(|output| output.id == selected)
                        .and_then(|output| output.workspace)
                })
                .filter(|workspace| workspace.number() == number)
                .or_else(|| {
                    self.outputs
                        .iter()
                        .filter_map(|output| output.workspace)
                        .find(|workspace| workspace.number() == number)
                })
                .unwrap_or(fallback_primary);
            let shared = WorkspaceId::shared(number);
            self.rename_workspace(primary, shared);
            for source in candidates
                .into_iter()
                .filter(|candidate| *candidate != primary)
            {
                self.merge_workspace(source, shared);
            }
        }

        let selected_workspace = self.selected_output.and_then(|selected| {
            self.outputs
                .iter()
                .find(|output| output.id == selected)
                .and_then(|output| output.workspace)
        });
        let mut seen = selected_workspace.into_iter().collect::<Vec<_>>();
        for output in &mut self.outputs {
            if Some(output.id) == self.selected_output {
                continue;
            }
            if output
                .workspace
                .is_some_and(|workspace| seen.contains(&workspace))
            {
                output.workspace = None;
            } else if let Some(workspace) = output.workspace {
                seen.push(workspace);
            }
        }
    }

    pub(super) fn rename_workspace(&mut self, old: WorkspaceId, new: WorkspaceId) {
        if old == new {
            return;
        }
        if let Some(workspace) = self.workspace_mut(old.into()) {
            workspace.id = new.into();
            workspace.home_output = new.output().or(workspace.home_output);
        }
        self.replace_workspace_references(old, new);
    }

    fn merge_workspace(&mut self, source: WorkspaceId, target: WorkspaceId) {
        if source == target {
            return;
        }
        let Some(index) = self
            .workspaces
            .iter()
            .position(|workspace| workspace.id == source.into())
        else {
            return;
        };
        let source = self.workspaces.remove(index);
        let migrated = source
            .tiled_order
            .iter()
            .chain(&source.floating_stack)
            .copied()
            .collect::<Vec<_>>();
        self.prepare_migrated_views(source.last_bounds, target, &migrated);
        if let Some(target_record) = self.workspace_mut(target.into()) {
            append_unique(&mut target_record.tiled_order, source.tiled_order);
            append_unique(&mut target_record.floating_stack, source.floating_stack);
            if target_record.focused.is_none() {
                target_record.focused = source.focused;
            }
        }
        if let Some(source_id) = source.id.numbered() {
            self.replace_workspace_references(source_id, target);
        }
    }

    pub(super) fn evacuate_workspace(&mut self, source: WorkspaceId, target: WorkspaceId) {
        if source == target {
            return;
        }
        let Some(source_index) = self
            .workspaces
            .iter()
            .position(|workspace| workspace.id == source.into())
        else {
            return;
        };
        let tiled = std::mem::take(&mut self.workspaces[source_index].tiled_order);
        let floating = std::mem::take(&mut self.workspaces[source_index].floating_stack);
        let focused = self.workspaces[source_index].focused.take();
        let source_bounds = self.workspaces[source_index].last_bounds;
        let migrated = tiled.iter().chain(&floating).copied().collect::<Vec<_>>();
        self.prepare_migrated_views(source_bounds, target, &migrated);
        if let Some(target_record) = self.workspace_mut(target.into()) {
            append_unique(&mut target_record.tiled_order, tiled);
            append_unique(&mut target_record.floating_stack, floating);
            if target_record.focused.is_none() {
                target_record.focused = focused;
            }
        }
        self.replace_workspace_references(source, target);
    }

    fn prepare_migrated_views(
        &mut self,
        source_bounds: Option<crate::layout::LayoutRect>,
        target: WorkspaceId,
        migrated: &[ViewId],
    ) {
        let target_bounds = self
            .workspace(target.into())
            .and_then(|workspace| {
                workspace.last_bounds.or_else(|| {
                    self.outputs
                        .iter()
                        .find(|output| Some(output.id) == workspace.home_output)
                        .map(|output| output.work_area)
                })
            })
            .or(source_bounds);
        // A hidden destination with no recorded area still needs one shared frame.
        if let Some(workspace) = self.workspace_mut(target.into()) {
            workspace.last_bounds = target_bounds;
        }
        for view in self
            .views
            .iter_mut()
            .filter(|view| migrated.contains(&view.id))
        {
            view.presentation = ViewPresentation::Normal;
            if let (Some(from), Some(to)) = (source_bounds, target_bounds) {
                view.relocate_floating_geometry(from, to);
            }
        }
    }

    fn replace_workspace_references(&mut self, old: WorkspaceId, new: WorkspaceId) {
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == WorkspaceRef::from(old))
        {
            view.workspace = new.into();
        }
        for output in self
            .outputs
            .iter_mut()
            .filter(|output| output.workspace == Some(old))
        {
            output.workspace = Some(new);
        }
        for memory in self
            .output_memory
            .iter_mut()
            .filter(|memory| memory.workspace == Some(old))
        {
            memory.workspace = Some(new);
        }
    }
}

fn append_unique(target: &mut Vec<ViewId>, source: Vec<ViewId>) {
    for view in source {
        if !target.contains(&view) {
            target.push(view);
        }
    }
}
