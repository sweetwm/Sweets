use sweets_config::{SpecialName, SpecialViewAction};

use super::super::{DesktopState, ViewId, WorkspaceRef};

/// a resolved family change to apply after capturing the presented scene
pub(crate) struct SpecialSelection {
    id: super::super::SpecialId,
    output: super::super::OutputId,
    root: Option<ViewId>,
}

impl DesktopState {
    pub(crate) fn plan_special_selection(
        &self,
        name: &SpecialName,
        action: SpecialViewAction,
    ) -> Option<SpecialSelection> {
        let Some(id) = self.special_id(name) else {
            tracing::debug!(%name, ?action, "special selection refused: unknown workspace");
            return None;
        };
        let Some(output) = self.host_output() else {
            tracing::debug!(%name, ?action, "special selection refused: no output");
            return None;
        };
        if self.overview_open() {
            tracing::debug!(%name, ?action, "special selection refused while Overview is open");
            return None;
        }
        let selected = if action == SpecialViewAction::All {
            None
        } else {
            let families = self.special_families(WorkspaceRef::Special(id));
            let eligible = families
                .iter()
                .filter(|family| family.eligible)
                .collect::<Vec<_>>();
            if eligible.is_empty() {
                tracing::debug!(%name, ?action, "special selection refused: no eligible family");
                return None;
            }
            let current = self
                .visible_special
                .filter(|visible| visible.id == id)
                .and_then(|visible| visible.selected_root);
            let remembered = self
                .specials
                .iter()
                .find(|special| special.id == id)
                .and_then(|special| special.remembered_family);
            if let Some(index) = eligible
                .iter()
                .position(|family| Some(family.root) == current)
            {
                let index = if action == SpecialViewAction::Next {
                    (index + 1) % eligible.len()
                } else {
                    (index + eligible.len() - 1) % eligible.len()
                };
                eligible.get(index).map(|family| family.root)
            } else {
                eligible
                    .iter()
                    .find(|family| Some(family.root) == remembered)
                    .or_else(|| {
                        if action == SpecialViewAction::Previous {
                            eligible.last()
                        } else {
                            eligible.first()
                        }
                    })
                    .map(|family| family.root)
            }
        };
        let before = self
            .visible_special
            .map(|visible| (visible.id, visible.output, visible.selected_root));
        if before == Some((id, output, selected)) {
            tracing::debug!(%name, ?action, "special selection is unchanged");
            return None;
        }
        Some(SpecialSelection {
            id,
            output,
            root: selected,
        })
    }

    #[cfg(test)]
    pub(crate) fn select_special_workspace(
        &mut self,
        name: &SpecialName,
        action: SpecialViewAction,
    ) -> bool {
        let Some(selection) = self.plan_special_selection(name, action) else {
            return false;
        };
        self.apply_special_selection(selection)
    }

    pub(crate) fn apply_special_selection(&mut self, selection: SpecialSelection) -> bool {
        let SpecialSelection {
            id,
            output,
            root: selected,
        } = selection;
        let before = self
            .visible_special
            .map(|visible| (visible.id, visible.output, visible.selected_root));
        self.show_special_workspace_on(id, output);
        if let Some(visible) = self.visible_special.as_mut() {
            visible.selected_root = selected;
        }
        if selected.is_none()
            && let Some(cover) = self.cover_for_workspace(WorkspaceRef::Special(id))
        {
            self.normalize_other_covers(WorkspaceRef::Special(id), cover);
        }
        self.refresh_special_selection(WorkspaceRef::Special(id));
        self.retile_workspace(WorkspaceRef::Special(id));
        self.repair_workspace_focus(WorkspaceRef::Special(id));
        before
            != self
                .visible_special
                .map(|visible| (visible.id, visible.output, visible.selected_root))
    }

    pub(in crate::desktop) fn refresh_special_selection(&mut self, workspace: WorkspaceRef) {
        let Some(visible) = self.visible_special.filter(|visible| {
            workspace == WorkspaceRef::Special(visible.id) && visible.selected_root.is_some()
        }) else {
            return;
        };
        let families = self.special_families(workspace);
        let selected = families
            .iter()
            .find(|family| {
                family.eligible
                    && visible
                        .selected_root
                        .is_some_and(|root| family.members.contains(&root))
            })
            .or_else(|| {
                families
                    .iter()
                    .find(|family| family.eligible && Some(family.root) > visible.selected_root)
            })
            .or_else(|| families.iter().find(|family| family.eligible));
        let Some(family) = selected else {
            self.hide_special_workspace();
            return;
        };
        if let Some(special) = self
            .specials
            .iter_mut()
            .find(|special| special.id == visible.id)
        {
            special.remembered_family = Some(family.root);
            special.selected_members.clone_from(&family.members);
        }
        if let Some(visible) = self.visible_special.as_mut() {
            visible.selected_root = Some(family.root);
        }
    }

    pub(crate) fn reveal_special_view(&mut self, id: ViewId) -> bool {
        let Some(workspace) = self.workspace_for_view(id) else {
            return false;
        };
        let revealed = self.reveal_special_workspace(workspace);
        let Some(visible) = self.visible_special.filter(|visible| {
            visible.selected_root.is_some() && workspace == WorkspaceRef::Special(visible.id)
        }) else {
            return revealed;
        };
        let family = self
            .special_families(workspace)
            .into_iter()
            .find(|family| family.members.contains(&id));
        let Some(family) = family else {
            return revealed;
        };
        let changed = visible.selected_root != Some(family.root);
        if let Some(visible) = self.visible_special.as_mut() {
            visible.selected_root = Some(family.root);
        }
        self.refresh_special_selection(workspace);
        let mut ancestor = id;
        for _ in 0..16 {
            let Some(parent) = self
                .view(ancestor)
                .and_then(|view| view.parent)
                .filter(|parent| family.members.contains(parent))
            else {
                break;
            };
            ancestor = parent;
        }
        if ancestor != id
            && self
                .group_shown(ancestor)
                .is_some_and(|shown| shown != ancestor)
        {
            self.remember_focus(workspace, ancestor);
            self.retain_focus_choice(ancestor);
        }
        self.retile_workspace(workspace);
        changed || revealed
    }
}
