use super::{DesktopState, OutputId, ViewMode, WorkspaceId, floating};
#[cfg(test)]
use super::{Direction, OutputDescriptor, ViewId};
use crate::layout::LayoutRect;

#[derive(Clone, Copy)]
pub(super) enum FloatingMigration {
    Translate,
    Preserve,
}

impl DesktopState {
    pub(crate) fn switch_workspace(&mut self, workspace: WorkspaceId) -> bool {
        if !self.workspace_enabled(workspace) {
            return false;
        }
        let previous_output = self.selected_output;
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
        let displaced = self
            .outputs
            .iter()
            .find(|output| output.id == target)
            .and_then(|output| output.workspace);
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
        if let Some(bounds) = bounds {
            let set_home = self
                .workspace(workspace)
                .is_some_and(|workspace| workspace.home_output.is_none());
            self.relocate_workspace(workspace, bounds, set_home.then_some(target));
        }
        if let Some(displaced) = displaced {
            self.retile_workspace(displaced);
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        self.remember_output_assignments_from_active();
        true
    }

    pub(crate) fn move_focused_to_workspace(&mut self, target: WorkspaceId) -> bool {
        self.move_focused_between_workspaces(target, None)
    }

    pub(super) fn move_focused_between_workspaces(
        &mut self,
        target: WorkspaceId,
        follow_output: Option<OutputId>,
    ) -> bool {
        let Some(view_id) = self.focused() else {
            return false;
        };
        self.move_view_between_workspaces(view_id, target, follow_output)
    }

    pub(super) fn move_view_between_workspaces(
        &mut self,
        view_id: super::ViewId,
        target: WorkspaceId,
        follow_output: Option<OutputId>,
    ) -> bool {
        self.move_view_between_workspaces_at(
            view_id,
            target,
            follow_output,
            None,
            FloatingMigration::Translate,
        )
    }

    pub(super) fn move_view_between_workspaces_at(
        &mut self,
        view_id: super::ViewId,
        target: WorkspaceId,
        follow_output: Option<OutputId>,
        tiled_index: Option<usize>,
        floating_migration: FloatingMigration,
    ) -> bool {
        if !self.workspace_enabled(target) {
            return false;
        }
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
        self.exit_cover(target);
        self.views[index].presentation = super::ViewPresentation::Normal;
        let source_bounds = self.bounds_for_workspace(source);
        let target_bounds = self.bounds_for_workspace(target);
        let target_output = follow_output.or_else(|| self.output_id_for_workspace(target));
        self.remove_from_workspace(source, view_id);
        self.views[index].workspace = target;
        if mode == ViewMode::Floating
            && let (Some(geometry), Some(source_bounds), Some(target_bounds)) = (
                self.views[index].floating_geometry,
                source_bounds,
                target_bounds,
            )
        {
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
                    tiled_index.unwrap_or(0).min(workspace.tiled_order.len()),
                    view_id,
                ),
                ViewMode::Floating => workspace.floating_stack.push(view_id),
            }
            workspace
                .focus_history
                .retain(|focused| *focused != view_id);
            workspace.focus_history.push(view_id);
            workspace.focused = Some(view_id);
            if workspace.home_output.is_none() {
                workspace.home_output = target_output;
            }
        }
        if let Some(output) = follow_output {
            self.selected_output = Some(output);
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
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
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
        assert!(desktop.move_focused_to_workspace(workspace(2)));

        assert!(!desktop.is_maximized(cover));
        assert_eq!(
            desktop
                .workspace(workspace(2))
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
        assert!(!desktop.move_focused_to_workspace(workspace(4)));
        assert!(desktop.workspace_enabled(workspace(3)));
        assert!(!desktop.workspace_enabled(workspace(4)));

        assert!(desktop.replace_workspace_count(5));
        assert_eq!(desktop.workspace_snapshots().len(), 5);
        assert!(desktop.switch_workspace(workspace(5)));
    }
}
