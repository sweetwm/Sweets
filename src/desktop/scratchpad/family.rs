//! managed parent links define family membership; process identity never does
use super::{DesktopState, ViewId, WorkspaceRef};
use crate::desktop::{ViewLifecycle, ViewMode, ViewPresentation};

impl DesktopState {
    pub(crate) fn scratchpad_root_for_view(&self, id: ViewId) -> Option<ViewId> {
        let workspace = self.workspace_for_view(id)?;
        self.scratchpads
            .iter()
            .find(|entry| entry.workspace.id == workspace)?
            .root
    }

    pub(in crate::desktop) fn view_descends_from(&self, mut child: ViewId, root: ViewId) -> bool {
        for _ in 0..16 {
            let Some(parent) = self.view(child).and_then(|view| view.parent) else {
                return false;
            };
            if parent == root {
                return true;
            }
            child = parent;
        }
        false
    }

    pub(crate) fn scratchpad_claim_has_mapped_children(&self, root: ViewId) -> bool {
        self.views
            .iter()
            .any(|view| self.is_mapped(view.id) && self.view_descends_from(view.id, root))
    }

    pub(super) fn adopt_scratchpad_descendants(&mut self, root: ViewId) {
        let Some(workspace) = self.workspace_for_view(root) else {
            return;
        };
        let children = self
            .views
            .iter()
            .filter(|view| self.view_descends_from(view.id, root))
            .map(|view| view.id)
            .collect::<Vec<_>>();
        for child in children {
            if self.workspace_for_view(child) == Some(workspace) {
                continue;
            }
            if self.is_mapped(child) {
                self.set_floating(child, self.target(child));
                if self.relocate_scratchpad_child(child, workspace).is_none() {
                    self.move_view_between_workspaces(child, workspace, None);
                }
            } else {
                self.set_unmapped_workspace(child, workspace);
                self.set_unmapped_floating(child, true);
            }
        }
    }

    /// reparenting one child must not release the independent tool root
    pub(in crate::desktop) fn relocate_scratchpad_child(
        &mut self,
        id: ViewId,
        target: WorkspaceRef,
    ) -> Option<bool> {
        let source = self.workspace_for_view(id)?;
        let root = self.scratchpad_root_for_view(id)?;
        if root == id {
            return None;
        }
        if source == target {
            return Some(false);
        }
        if self.workspace(target).is_none() {
            return Some(false);
        }
        let members = self
            .views
            .iter()
            .filter(|view| view.id == id || self.view_descends_from(view.id, id))
            .map(|view| view.id)
            .collect::<Vec<_>>();
        for member in members {
            self.remove_from_workspace(source, member);
            if let Some(view) = self.views.iter_mut().find(|view| view.id == member) {
                view.workspace = target;
                view.mode = ViewMode::Floating;
                view.presentation = ViewPresentation::Normal;
                if view.lifecycle == ViewLifecycle::Mapped
                    && let Some(record) = self.workspace_mut(target)
                {
                    record.floating_stack.push(member);
                }
            }
        }
        self.retile_workspace(source);
        self.retile_workspace(target);
        self.repair_workspace_focus(source);
        Some(true)
    }

    pub(in crate::desktop) fn release_unparented_scratchpad_child(&mut self, id: ViewId) {
        let Some(root) = self.scratchpad_root_for_view(id) else {
            return;
        };
        if root == id || self.view_descends_from(id, root) {
            return;
        }
        let Some(index) = self
            .scratchpads
            .iter()
            .position(|entry| entry.root == Some(root))
        else {
            return;
        };
        let hidden = self.scratchpads[index].host.is_none();
        let target = self.scratchpads[index]
            .last_host
            .filter(|workspace| self.workspace((*workspace).into()).is_some())
            .or_else(|| self.selected_numbered_workspace_id())
            .unwrap_or(crate::desktop::DEFAULT_WORKSPACE);
        let members = self
            .views
            .iter()
            .filter(|view| view.id == id || self.view_descends_from(view.id, id))
            .map(|view| view.id)
            .collect::<Vec<_>>();
        self.relocate_scratchpad_child(id, target.into());
        if hidden {
            for member in members {
                self.set_minimized(member, true);
            }
        }
    }
}
