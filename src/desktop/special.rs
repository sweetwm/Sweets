use super::{DesktopState, OutputId, ViewId, ViewLifecycle, WorkspaceRef};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.special_output.is_some()
    }

    pub(crate) fn special_workspace_active(&self) -> bool {
        self.special_output.is_some() && self.special_output == self.selected_output
    }

    pub(crate) fn special_workspace_output_name(&self) -> Option<&str> {
        let output = self.special_output?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.name.as_str())
    }

    pub(crate) fn special_workspace_output(&self) -> Option<(&str, LayoutRect)> {
        let output = self.special_output?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| (output.name.as_str(), output.bounds))
    }

    pub(crate) fn special_workspace_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id) == Some(WorkspaceRef::Special)
    }

    pub(crate) fn special_workspace_views(&self) -> Vec<ViewId> {
        self.views
            .iter()
            .filter(|view| {
                view.workspace == WorkspaceRef::Special && view.lifecycle == ViewLifecycle::Mapped
            })
            .map(|view| view.id)
            .collect()
    }

    pub(crate) fn toggle_special_workspace(&mut self) -> bool {
        if self.special_workspace_visible() {
            self.hide_special_workspace();
            return true;
        }
        let Some(output) = self
            .selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
        else {
            return false;
        };
        self.show_special_workspace_on(output)
    }

    pub(crate) fn show_special_workspace(&mut self) -> bool {
        if self.special_workspace_visible() {
            return false;
        }
        let Some(output) = self
            .selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
        else {
            return false;
        };
        self.show_special_workspace_on(output)
    }

    pub(crate) fn move_focused_to_special_workspace(&mut self) -> bool {
        let Some(view) = self.focused() else {
            return false;
        };
        if self.special_workspace_contains(view) {
            return false;
        }
        let source = self.workspace_for_view(view);
        if !self.move_view_between_workspaces(view, WorkspaceRef::Special, self.special_output) {
            return false;
        }
        if self.special_workspace_visible() {
            self.remember_focus(WorkspaceRef::Special, view);
        } else if let Some(source) = source {
            self.repair_workspace_focus(source);
        }
        true
    }

    pub(super) fn show_special_workspace_on(&mut self, output: OutputId) -> bool {
        let Some(bounds) = self
            .outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.work_area)
        else {
            return false;
        };
        if self.special_output == Some(output) {
            return false;
        }
        let previous_bounds = self.special_workspace.last_bounds;
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == WorkspaceRef::Special)
        {
            let (Some(previous), Some(geometry)) = (previous_bounds, view.floating_geometry) else {
                continue;
            };
            let translated =
                LayoutRect::new(
                    (
                        bounds.location.0.saturating_add(
                            geometry.location.0.saturating_sub(previous.location.0),
                        ),
                        bounds.location.1.saturating_add(
                            geometry.location.1.saturating_sub(previous.location.1),
                        ),
                    ),
                    geometry.size,
                );
            view.floating_geometry = Some(super::floating::clamp_recoverable(translated, bounds));
        }
        self.special_output = Some(output);
        self.selected_output = Some(output);
        if let Some(workspace) = self.workspace_mut(WorkspaceRef::Special) {
            workspace.last_bounds = Some(bounds);
        }
        self.retile_workspace(WorkspaceRef::Special);
        self.repair_workspace_focus(WorkspaceRef::Special);
        true
    }

    pub(super) fn hide_special_workspace(&mut self) {
        self.special_output = None;
        if let Some(workspace) = self.selected_workspace_id() {
            self.repair_workspace_focus(workspace);
        }
    }

    pub(super) fn hide_empty_special_workspace(&mut self) {
        if !self.special_workspace_visible() {
            return;
        }
        let empty = self
            .workspace(WorkspaceRef::Special)
            .is_none_or(|workspace| {
                workspace.tiled_order.is_empty() && workspace.floating_stack.is_empty()
            });
        if empty {
            self.hide_special_workspace();
        }
    }

    pub(super) fn repair_special_output(&mut self) {
        let Some(current) = self.special_output else {
            return;
        };
        if self.outputs.iter().any(|output| output.id == current) {
            return;
        }
        let replacement = self
            .selected_output
            .filter(|selected| self.outputs.iter().any(|output| output.id == *selected))
            .or_else(|| self.outputs.first().map(|output| output.id));
        if let Some(output) = replacement {
            self.show_special_workspace_on(output);
        } else {
            self.hide_special_workspace();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desktop::{Direction, OutputDescriptor},
        layout::{LayoutKind, LayoutRect},
    };

    fn desktop() -> DesktopState {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        desktop
    }

    #[test]
    fn visible_special_workspace_owns_new_windows_and_overlays_numbered_views() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        assert!(desktop.toggle_special_workspace());

        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));
        assert_eq!(
            desktop.workspace_for_view(special),
            Some(WorkspaceRef::Special)
        );
        assert!(desktop.is_visible(base));
        assert!(desktop.is_visible(special));
        assert_eq!(
            desktop.stacking_top_to_bottom().collect::<Vec<_>>(),
            [special, base]
        );

        assert!(desktop.toggle_special_workspace());
        assert!(!desktop.special_workspace_visible());
        assert!(!desktop.is_visible(special));
        assert_eq!(desktop.focused(), Some(base));
    }

    #[test]
    fn hidden_special_workspace_persists_and_auto_hides_after_its_final_unmap() {
        let mut desktop = desktop();
        let base = desktop.create_view(false).expect("base view");
        assert!(desktop.map_view(base));
        let moved = desktop.create_view(false).expect("moved view");
        assert!(desktop.map_view(moved));
        assert!(desktop.move_focused_to_special_workspace());
        assert!(!desktop.special_workspace_visible());
        assert_eq!(
            desktop.workspace_for_view(moved),
            Some(WorkspaceRef::Special)
        );

        assert!(desktop.toggle_special_workspace());
        assert_eq!(desktop.focused(), Some(moved));
        assert!(desktop.set_layout(LayoutKind::Monocle));
        assert_eq!(desktop.layout_for_view(moved), Some(LayoutKind::Monocle));
        assert!(desktop.unmap_view(moved));
        assert!(!desktop.special_workspace_visible());
    }

    #[test]
    fn explicit_output_focus_rehosts_special_workspace_and_remembered_float_geometry() {
        let mut desktop = desktop();
        assert!(desktop.toggle_special_workspace());
        let floating = desktop.create_view(true).expect("floating view");
        assert!(desktop.map_view(floating));
        assert_eq!(desktop.output_name_for_view(floating), Some("left"));

        assert!(desktop.focus_output(Direction::Right));
        assert_eq!(desktop.output_name_for_view(floating), Some("right"));
        let target = desktop.target(floating).expect("floating target");
        assert!(target.location.0 >= 800);
        assert!(target.location.1 >= 0);
    }

    #[test]
    fn visible_special_workspace_does_not_block_another_output() {
        let mut desktop = desktop();
        let left = desktop.create_view(false).expect("left view");
        assert!(desktop.map_view(left));
        assert!(desktop.select_output_at((900.0, 100.0)));
        let right = desktop.create_view(false).expect("right view");
        assert!(desktop.map_view(right));
        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(desktop.toggle_special_workspace());
        let special = desktop.create_view(false).expect("special view");
        assert!(desktop.map_view(special));

        assert!(desktop.select_output_at((900.0, 100.0)));
        assert!(desktop.special_workspace_visible());
        assert!(!desktop.special_workspace_active());
        assert_eq!(desktop.special_workspace_output_name(), Some("left"));
        assert_eq!(desktop.focused(), Some(right));
        assert!(desktop.is_visible(special));
        assert!(desktop.is_visible(right));

        let opened = desktop.create_view(false).expect("new right view");
        assert!(desktop.map_view(opened));
        assert_ne!(
            desktop.workspace_for_view(opened),
            Some(WorkspaceRef::Special)
        );
        assert_eq!(desktop.output_name_for_view(opened), Some("right"));

        assert!(desktop.select_output_at((100.0, 100.0)));
        assert!(desktop.special_workspace_active());
        assert_eq!(desktop.focused(), Some(special));
    }
}
