use std::collections::HashSet;

#[cfg(test)]
use super::ViewId;
use super::{DesktopState, OutputId, OutputRecord, ViewMode, WorkspaceId, floating};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn sync_outputs(&mut self, active: Vec<(String, LayoutRect)>) {
        let previous = std::mem::take(&mut self.outputs);
        let mut outputs = Vec::with_capacity(active.len());
        for (name, bounds) in active {
            let previous_output = previous.iter().find(|output| output.name == name);
            let id = previous_output
                .map(|output| output.id)
                .or_else(|| {
                    self.known_outputs
                        .iter()
                        .find_map(|(known, id)| (known == &name).then_some(*id))
                })
                .unwrap_or_else(|| self.allocate_output_id(&name));
            outputs.push(OutputRecord {
                id,
                name,
                bounds,
                workspace: previous_output.and_then(|output| output.workspace),
            });
        }

        let mut assigned = HashSet::new();
        for output in &mut outputs {
            if output
                .workspace
                .is_none_or(|workspace| !assigned.insert(workspace))
            {
                output.workspace = None;
            }
        }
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
                    self.workspaces
                        .iter()
                        .find(|workspace| !assigned.contains(&workspace.id))
                })
                .map(|workspace| workspace.id);
            if let Some(workspace) = output.workspace {
                assigned.insert(workspace);
            }
        }

        let selected_exists = self
            .selected_output
            .is_some_and(|selected| outputs.iter().any(|output| output.id == selected));
        if !selected_exists {
            self.selected_output = outputs.first().map(|output| output.id);
        }
        for output in &outputs {
            if let Some(workspace) = output
                .workspace
                .and_then(|workspace| self.workspace_mut(workspace))
            {
                workspace.home_output = Some(output.id);
                workspace.last_bounds = Some(output.bounds);
            }
        }
        self.outputs = outputs;
        self.retile_all();
        self.repair_focus();
    }

    pub(crate) fn switch_workspace(&mut self, workspace: WorkspaceId) -> bool {
        let previous_output = self.selected_output;
        let previous_workspace = self.selected_workspace_id();
        if let Some(output) = self.output_id_for_workspace(workspace) {
            self.selected_output = Some(output);
            self.repair_workspace_focus(workspace);
            return previous_output != Some(output);
        }

        let Some(current) = self
            .selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
        else {
            return false;
        };
        let target = self
            .workspace(workspace)
            .and_then(|workspace| workspace.home_output)
            .filter(|home| self.outputs.iter().any(|output| output.id == *home))
            .unwrap_or(current);
        let bounds = self
            .outputs
            .iter()
            .find(|output| output.id == target)
            .map(|output| output.bounds);
        let Some(output) = self.outputs.iter_mut().find(|output| output.id == target) else {
            return false;
        };
        output.workspace = Some(workspace);
        self.selected_output = Some(target);
        if let Some(record) = self.workspace_mut(workspace) {
            record.home_output = Some(target);
            record.last_bounds = bounds;
        }
        if let Some(previous_workspace) = previous_workspace {
            self.retile_workspace(previous_workspace);
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(crate) fn move_focused_to_workspace(&mut self, target: WorkspaceId) -> bool {
        let Some(view_id) = self.focused() else {
            return false;
        };
        let Some(source) = self.workspace_for_view(view_id) else {
            return false;
        };
        if source == target {
            return false;
        }
        let Some(index) = self.views.iter().position(|view| view.id == view_id) else {
            return false;
        };
        let mode = self.views[index].mode;
        let source_bounds = self.bounds_for_workspace(source);
        let target_bounds = self.bounds_for_workspace(target);
        let selected_output = self.selected_output;
        self.remove_from_workspace(source, view_id);
        self.views[index].workspace = target;
        if mode == ViewMode::Floating
            && let (Some(geometry), Some(source_bounds), Some(target_bounds)) = (
                self.views[index].floating_geometry,
                source_bounds,
                target_bounds,
            )
        {
            let translated = LayoutRect::new(
                (
                    target_bounds.location.0.saturating_add(
                        geometry.location.0.saturating_sub(source_bounds.location.0),
                    ),
                    target_bounds.location.1.saturating_add(
                        geometry.location.1.saturating_sub(source_bounds.location.1),
                    ),
                ),
                geometry.size,
            );
            self.views[index].floating_geometry =
                Some(floating::clamp_recoverable(translated, target_bounds));
        }

        if let Some(workspace) = self.workspace_mut(target) {
            match mode {
                ViewMode::Tiled => workspace.tiled_order.insert(0, view_id),
                ViewMode::Floating => workspace.floating_stack.push(view_id),
            }
            workspace
                .focus_history
                .retain(|focused| *focused != view_id);
            workspace.focus_history.push(view_id);
            workspace.focused = Some(view_id);
            if workspace.home_output.is_none() {
                workspace.home_output = selected_output;
            }
        }
        self.repair_workspace_focus(source);
        self.retile_workspace(source);
        self.retile_workspace(target);
        true
    }

    #[cfg(test)]
    fn workspace_number_for_view(&self, id: ViewId) -> Option<u8> {
        self.workspace_for_view(id).map(WorkspaceId::number)
    }

    fn allocate_output_id(&mut self, name: &str) -> OutputId {
        let id = OutputId(self.next_output_id);
        self.next_output_id = self.next_output_id.saturating_add(1);
        self.known_outputs.push((name.to_owned(), id));
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::DEFAULT_WORKSPACE;

    fn workspace(number: u8) -> WorkspaceId {
        WorkspaceId::from_number(number).unwrap_or(DEFAULT_WORKSPACE)
    }

    fn two_output_desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            ("left".to_owned(), LayoutRect::new((0, 0), (800, 600))),
            ("right".to_owned(), LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    #[test]
    fn switching_uses_unique_visible_workspaces_and_restores_local_focus() {
        let mut desktop = two_output_desktop();
        let first = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(first));
        assert_eq!(desktop.workspace_number_for_view(first), Some(1));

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
    fn moving_views_repairs_source_focus_and_preserves_mode_and_geometry() {
        let mut desktop = two_output_desktop();
        let survivor = desktop.create_view(false).unwrap_or(ViewId(0));
        let moved = desktop.create_view(false).unwrap_or(ViewId(0));
        assert!(desktop.map_view(survivor));
        assert!(desktop.map_view(moved));
        assert!(desktop.toggle_focused_floating((400, 300)));
        let floating_geometry = desktop.target(moved);

        assert!(desktop.move_focused_to_workspace(workspace(2)));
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

        assert!(desktop.move_focused_to_workspace(workspace(3)));
        assert_eq!(desktop.focused(), None);
        assert!(!desktop.is_visible(moved));
        assert!(desktop.switch_workspace(workspace(3)));
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.is_floating(moved));
    }
}
