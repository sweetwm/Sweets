use super::{DesktopState, OutputId, ViewId, ViewLifecycle, WorkspaceRef, floating};
use crate::layout::LayoutRect;

const DEFAULT_DIALOG_SIZE: (i32, i32) = (640, 480);

struct DialogPlacement {
    workspace: WorkspaceRef,
    geometry: LayoutRect,
}

struct FocusSnapshot {
    selected_output: Option<OutputId>,
    target_focus: Option<ViewId>,
    child_was_focused: bool,
}

impl DesktopState {
    /// resolves a view's direct managed parent while that parent remains mapped
    pub(crate) fn mapped_parent(&self, id: ViewId) -> Option<ViewId> {
        self.view(id)?
            .parent
            .filter(|&parent| self.is_mapped(parent))
    }

    /// retains a managed parent for policy, rejecting cycles and overly deep chains
    pub(crate) fn set_view_parent(&mut self, id: ViewId, parent: Option<ViewId>) -> bool {
        let mut ancestor = parent;
        for _ in 0..16 {
            if ancestor == Some(id) {
                tracing::debug!(?id, ?parent, "refused a cyclic view parent");
                return false;
            }
            let Some(next) = ancestor
                .and_then(|id| self.view(id))
                .and_then(|view| view.parent)
            else {
                ancestor = None;
                break;
            };
            ancestor = Some(next);
        }
        if ancestor.is_some() {
            tracing::debug!(?id, ?parent, "refused a view parent beyond the depth bound");
            return false;
        }
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.parent == parent {
            return false;
        }
        view.parent = parent;
        let workspace = view.workspace;
        if parent.is_none() {
            self.release_unparented_scratchpad_child(id);
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(crate) fn set_dialog_parent(&mut self, id: ViewId, parent: ViewId) -> bool {
        if id == parent {
            return false;
        }
        let transferring_child = self.is_scratchpad(id)
            && self.scratchpad_root_for_view(id) != Some(id)
            && self.workspace_for_view(id) != self.workspace_for_view(parent);
        if self.is_covering(id) && !transferring_child {
            return false;
        }
        let Some(placement) = self.dialog_placement(id, parent) else {
            return false;
        };
        let focus = self.dialog_focus_snapshot(id, placement.workspace);
        if transferring_child {
            self.set_presentation(id, super::ViewPresentation::Normal);
        }
        let mut changed = self.set_dialog_floating(id);
        changed |= self.relocate_dialog(id, placement.workspace, focus);
        changed |= self.set_dialog_geometry(id, placement.geometry);
        changed
    }

    fn dialog_placement(&self, id: ViewId, parent: ViewId) -> Option<DialogPlacement> {
        let workspace = self.workspace_for_view(parent)?;
        let parent = self
            .target(parent)
            .or_else(|| self.view(parent).and_then(|view| view.floating_geometry))?;
        let child_size = self
            .target(id)
            .or_else(|| self.view(id).and_then(|view| view.floating_geometry))
            .map(|target| target.size)
            .unwrap_or(DEFAULT_DIALOG_SIZE);
        let bounds = self.bounds_for_workspace(workspace).unwrap_or(parent);
        let centered = LayoutRect::new(
            (
                parent
                    .location
                    .0
                    .saturating_add((parent.size.0 - child_size.0) / 2),
                parent
                    .location
                    .1
                    .saturating_add((parent.size.1 - child_size.1) / 2),
            ),
            child_size,
        );
        Some(DialogPlacement {
            workspace,
            geometry: floating::clamp_recoverable(centered, bounds),
        })
    }

    fn dialog_focus_snapshot(&self, id: ViewId, workspace: WorkspaceRef) -> FocusSnapshot {
        FocusSnapshot {
            selected_output: self.selected_output,
            target_focus: self
                .workspace(workspace)
                .and_then(|workspace| workspace.focused),
            child_was_focused: self.focused() == Some(id),
        }
    }

    fn relocate_dialog(
        &mut self,
        id: ViewId,
        workspace: WorkspaceRef,
        focus: FocusSnapshot,
    ) -> bool {
        if self.workspace_for_view(id) == Some(workspace) {
            return false;
        }
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| view.id == id && view.lifecycle == ViewLifecycle::Unmapped)
        {
            view.workspace = workspace;
            return true;
        }
        let changed = self
            .relocate_scratchpad_child(id, workspace)
            .unwrap_or_else(|| self.move_view_between_workspaces(id, workspace, None));
        if focus.child_was_focused {
            self.focus(id);
            return changed;
        }
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.focused = focus.target_focus;
        }
        self.set_selected_output(focus.selected_output);
        self.repair_workspace_focus(workspace);
        changed
    }

    fn set_dialog_geometry(&mut self, id: ViewId, geometry: LayoutRect) -> bool {
        let Some(view) = self.views.iter_mut().find(|view| view.id == id) else {
            return false;
        };
        if view.floating_geometry == Some(geometry) && view.target == Some(geometry) {
            return false;
        }
        view.floating_geometry = Some(geometry);
        if view.lifecycle == ViewLifecycle::Mapped {
            view.target = Some(geometry);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{DEFAULT_WORKSPACE, OutputDescriptor, WorkspaceId};

    #[test]
    fn late_parenting_follows_parent_without_stealing_focus() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        let child = desktop.create_view(false).unwrap_or(ViewId(0));
        let workspace = WorkspaceId::from_number(2).unwrap_or(DEFAULT_WORKSPACE);
        let parent = desktop
            .create_view_on_workspace(false, workspace)
            .unwrap_or(ViewId(0));
        assert!(desktop.map_view(child));
        assert!(desktop.map_view(parent));

        assert!(desktop.set_dialog_parent(child, parent));
        assert_eq!(desktop.workspace_for_view(child), Some(workspace.into()));
        assert!(desktop.is_floating(child));
        assert_eq!(desktop.focused(), Some(parent));
        assert_eq!(
            desktop.target(child),
            Some(LayoutRect::new((900, 50), (800, 600)))
        );
    }

    #[test]
    fn pre_map_parenting_does_not_duplicate_workspace_membership() {
        let mut desktop = DesktopState::default();
        desktop.sync_outputs(vec![
            OutputDescriptor::test("left", LayoutRect::new((0, 0), (800, 600))),
            OutputDescriptor::test("right", LayoutRect::new((800, 0), (1000, 700))),
        ]);
        let child = desktop.create_view(false).unwrap_or(ViewId(0));
        let workspace = WorkspaceId::from_number(2).unwrap_or(DEFAULT_WORKSPACE);
        let parent = desktop
            .create_view_on_workspace(false, workspace)
            .unwrap_or(ViewId(0));
        assert!(desktop.map_view(parent));

        assert!(desktop.set_dialog_parent(child, parent));
        assert!(desktop.map_view(child));
        assert_eq!(desktop.workspace_for_view(child), Some(workspace.into()));
        assert_eq!(
            desktop
                .stacking_top_to_bottom()
                .filter(|candidate| *candidate == child)
                .count(),
            1
        );
    }
}
