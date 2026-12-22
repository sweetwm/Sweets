mod family;
mod selection;

pub(crate) use selection::SpecialSelection;

#[cfg(test)]
mod tests;

use sweets_config::{MAX_SPECIAL_WORKSPACES, SpecialName};

use super::{
    DesktopState, OutputId, SpecialId, SpecialWorkspace, ViewId, ViewLifecycle, VisibleSpecial,
    WorkspaceRecord, WorkspaceRef,
};
use crate::layout::LayoutRect;

impl DesktopState {
    pub(crate) fn replace_special_config(&mut self, config: sweets_config::SpecialConfig) {
        self.hide_special_on_workspace_change = config.hide_on_workspace_change();
    }

    pub(crate) fn special_hides_on_workspace_change(&self) -> bool {
        self.hide_special_on_workspace_change
    }

    pub(super) fn hide_special_on_changed_outputs(&mut self, outputs: &[OutputId]) {
        if self.hide_special_on_workspace_change
            && self
                .special_output()
                .is_some_and(|host| outputs.contains(&host))
        {
            self.hide_special_workspace();
        }
    }

    /// the output hosting the special workspace that is currently shown
    pub(super) fn special_output(&self) -> Option<OutputId> {
        self.visible_special.map(|visible| visible.output)
    }

    /// the special workspace that is currently shown, as a workspace reference
    pub(super) fn visible_special_ref(&self) -> Option<WorkspaceRef> {
        self.visible_special
            .map(|visible| WorkspaceRef::Special(visible.id))
    }

    /// every live special workspace, shown or not, as workspace references
    pub(super) fn special_refs(&self) -> Vec<WorkspaceRef> {
        self.specials
            .iter()
            .map(|special| WorkspaceRef::Special(special.id))
            .collect()
    }

    pub(crate) fn special_workspace_visible(&self) -> bool {
        self.visible_special.is_some()
    }

    pub(crate) fn special_workspace_active(&self) -> bool {
        self.special_output().is_some() && self.special_output() == self.selected_output
    }

    pub(crate) fn special_obscures_view(&self, id: ViewId) -> bool {
        self.workspace_for_view(id).is_some_and(|workspace| {
            !workspace.is_special()
                && self.special_output().is_some()
                && self.output_id_for_workspace(workspace) == self.special_output()
        })
    }

    pub(crate) fn exit_special_over(&mut self, id: ViewId) -> bool {
        if !self.special_obscures_view(id) {
            return false;
        }
        self.hide_special_workspace();
        true
    }

    pub(crate) fn special_workspace_named_visible(&self, name: &SpecialName) -> bool {
        self.visible_special
            .zip(self.special_id(name))
            .is_some_and(|(visible, id)| visible.id == id)
    }

    pub(crate) fn special_workspace_is_empty(&self, name: &SpecialName) -> bool {
        let Some(id) = self.special_id(name) else {
            return true;
        };
        self.specials
            .iter()
            .find(|special| special.id == id)
            .is_none_or(|special| Self::record_is_empty(&special.workspace))
    }

    pub(crate) fn special_workspace_output_name(&self) -> Option<&str> {
        let output = self.special_output()?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| output.name.as_str())
    }

    pub(crate) fn special_workspace_output(&self) -> Option<(&str, LayoutRect)> {
        let output = self.special_output()?;
        self.outputs
            .iter()
            .find(|candidate| candidate.id == output)
            .map(|output| (output.name.as_str(), output.bounds))
    }

    /// whether this view belongs to any special workspace, shown or not
    pub(crate) fn special_workspace_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id)
            .is_some_and(WorkspaceRef::is_special)
    }

    /// a view assigned to a hidden special must not claim automatic focus
    pub(crate) fn hidden_special_contains(&self, id: ViewId) -> bool {
        self.workspace_for_view(id).is_some_and(|workspace| {
            workspace.is_special()
                && (self.visible_special_ref() != Some(workspace) || !self.special_allows_view(id))
        })
    }

    /// assigns an unmapped view to a named special without revealing it
    pub(crate) fn place_unmapped_in_special(&mut self, id: ViewId, name: &SpecialName) -> bool {
        let Some(special) = self.ensure_special(name) else {
            return false;
        };
        self.set_unmapped_workspace(id, WorkspaceRef::Special(special));
        true
    }

    /// every live special workspace, in creation order, with the views it holds
    pub(crate) fn special_workspaces(&self) -> Vec<(SpecialName, Option<&str>, Vec<ViewId>)> {
        self.specials
            .iter()
            .map(|special| {
                let output = (self.visible_special.map(|visible| visible.id) == Some(special.id))
                    .then(|| self.special_workspace_output_name())
                    .flatten();
                (
                    special.name.clone(),
                    output,
                    self.views_in_special(special.id),
                )
            })
            .collect()
    }

    /// the name of the special workspace holding this view, if any
    pub(crate) fn special_name_for_view(&self, id: ViewId) -> Option<&SpecialName> {
        let special = self.workspace_for_view(id)?.special()?;
        self.specials
            .iter()
            .find(|candidate| candidate.id == special)
            .map(|special| &special.name)
    }

    fn views_in_special(&self, id: SpecialId) -> Vec<ViewId> {
        self.views
            .iter()
            .filter(|view| {
                view.workspace == WorkspaceRef::Special(id)
                    && view.lifecycle == ViewLifecycle::Mapped
            })
            .map(|view| view.id)
            .collect()
    }

    fn special_id(&self, name: &SpecialName) -> Option<SpecialId> {
        self.specials
            .iter()
            .find(|special| &special.name == name)
            .map(|special| special.id)
    }

    /// resolves a name to its record, creating one when the bound allows it
    fn ensure_special(&mut self, name: &SpecialName) -> Option<SpecialId> {
        if let Some(id) = self.special_id(name) {
            return Some(id);
        }
        if self.specials.len() >= MAX_SPECIAL_WORKSPACES {
            tracing::warn!(
                name = %name,
                limit = MAX_SPECIAL_WORKSPACES,
                "refusing a special workspace beyond the supported count"
            );
            return None;
        }
        // refuse rather than alias at exhaustion: handles are never reused, so
        // a retained `SlotMemory` naming a retired workspace can never come
        // back matching a different name
        let Some(next) = self.next_special_id.checked_add(1) else {
            tracing::warn!("special workspace handles are exhausted for this session");
            return None;
        };
        let id = SpecialId(self.next_special_id);
        self.next_special_id = next;
        self.specials.push(SpecialWorkspace {
            id,
            name: name.clone(),
            remembered_family: None,
            selected_members: Vec::new(),
            workspace: self.new_configured_workspace(WorkspaceRef::Special(id), None),
        });
        Some(id)
    }

    /// applies the set of names the accepted configuration addresses
    pub(crate) fn replace_special_names(&mut self, names: &[SpecialName]) {
        // prune before creating: a session that filled the map with ad-hoc
        // names over IPC must not be able to keep a configured one out of it
        self.configured_names = names.to_vec();
        self.prune_special_workspaces();
        for name in names {
            self.ensure_special(name);
        }
    }

    /// drops every record the configuration no longer names that holds nothing
    /// and is not shown
    fn prune_special_workspaces(&mut self) {
        let visible = self.visible_special.map(|visible| visible.id);
        let configured = std::mem::take(&mut self.configured_names);
        let views = &self.views;
        self.specials.retain(|special| {
            configured.contains(&special.name)
                || Some(special.id) == visible
                || views
                    .iter()
                    .any(|view| view.workspace == WorkspaceRef::Special(special.id))
        });
        self.configured_names = configured;
    }

    fn record_is_empty(workspace: &WorkspaceRecord) -> bool {
        workspace.tiled_order.is_empty() && workspace.floating_stack.is_empty()
    }

    pub(crate) fn toggle_special_workspace(&mut self, name: &SpecialName) -> bool {
        if self.special_workspace_named_visible(name) {
            self.hide_special_workspace();
            return true;
        }
        let Some(output) = self.host_output() else {
            tracing::debug!(%name, "special workspace reveal refused: no output");
            return false;
        };
        let Some(bounds) = self.special_reveal_bounds(output) else {
            return false;
        };
        let Some(id) = self.ensure_special(name) else {
            return false;
        };
        self.show_special_workspace(id, output, bounds)
    }

    /// shows the special workspace a view already belongs to
    pub(crate) fn reveal_special_workspace(&mut self, workspace: WorkspaceRef) -> bool {
        let Some(id) = workspace.special() else {
            return false;
        };
        if self.visible_special.map(|visible| visible.id) == Some(id) {
            return false;
        }
        let Some(output) = self.host_output() else {
            return false;
        };
        self.show_special_workspace_on(id, output)
    }

    pub(crate) fn move_focused_to_special_workspace(&mut self, name: &SpecialName) -> bool {
        let Some(view) = self.focused() else {
            return false;
        };
        let Some(id) = self.ensure_special(name) else {
            return false;
        };
        let target = WorkspaceRef::Special(id);
        if self.workspace_for_view(view) == Some(target) {
            return false;
        }
        let source = self.workspace_for_view(view);
        let host = (self.visible_special.map(|visible| visible.id) == Some(id))
            .then(|| self.special_output())
            .flatten();
        if !self.move_view_between_workspaces_at(
            view,
            target,
            host.map(super::workspace::WorkspaceOutput::Follow),
            self.carry_group_entry(view, super::workspace::TiledEntry::Default),
            super::workspace::FloatingMigration::Translate,
        ) {
            return false;
        }
        if host.is_some() {
            self.remember_focus(target, view);
            self.reveal_view(view);
        } else if let Some(source) = source {
            self.repair_workspace_focus(source);
        }
        true
    }

    fn host_output(&self) -> Option<OutputId> {
        self.selected_output
            .or_else(|| self.outputs.first().map(|output| output.id))
    }

    fn special_reveal_bounds(&self, output: OutputId) -> Option<LayoutRect> {
        if self.overview_open() {
            tracing::debug!("special workspace reveal refused while overview is open");
            return None;
        }
        let Some(output) = self.outputs.iter().find(|candidate| candidate.id == output) else {
            tracing::debug!(
                ?output,
                "special workspace reveal refused: output unavailable"
            );
            return None;
        };
        Some(output.bounds)
    }

    pub(super) fn show_special_workspace_on(&mut self, id: SpecialId, output: OutputId) -> bool {
        let Some(bounds) = self.special_reveal_bounds(output) else {
            return false;
        };
        self.show_special_workspace(id, output, bounds)
    }

    fn show_special_workspace(
        &mut self,
        id: SpecialId,
        output: OutputId,
        bounds: LayoutRect,
    ) -> bool {
        if self.visible_special.map(|visible| visible.id) == Some(id)
            && self.special_output() == Some(output)
        {
            return false;
        }
        let workspace = WorkspaceRef::Special(id);
        let previous_bounds = self
            .workspace(workspace)
            .and_then(|workspace| workspace.last_bounds);
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace)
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
        // showing a second one hides the first, so the previously shown views
        // leave the scene in the same turn the incoming ones enter it
        let displaced = self
            .visible_special
            .map(|visible| visible.id)
            .filter(|previous| *previous != id);
        let selected_root = self
            .visible_special
            .filter(|visible| visible.id == id)
            .and_then(|visible| visible.selected_root);
        self.visible_special = Some(VisibleSpecial {
            id,
            output,
            selected_root,
        });
        self.set_selected_output(Some(output));
        self.hide_stale_scratchpads();
        if let Some(workspace) = self.workspace_mut(workspace) {
            workspace.last_bounds = Some(bounds);
        }
        if let Some(displaced) = displaced {
            self.retile_workspace(WorkspaceRef::Special(displaced));
            self.prune_special_workspaces();
        }
        self.retile_workspace(workspace);
        self.repair_workspace_focus(workspace);
        true
    }

    pub(crate) fn hide_special_workspace(&mut self) {
        self.visible_special = None;
        self.cancel_stale_scratchpad_reveals();
        if let Some(workspace) = self.selected_workspace_id() {
            self.repair_workspace_focus(workspace);
        }
        self.prune_special_workspaces();
    }

    /// hides the shown special workspace once its final view leaves, and drops
    /// every emptied record the configuration no longer names
    pub(super) fn retire_empty_special_workspaces(&mut self) {
        if let Some(visible) = self.visible_special
            && self
                .workspace(WorkspaceRef::Special(visible.id))
                .is_none_or(Self::record_is_empty)
        {
            self.hide_special_workspace();
        } else {
            self.prune_special_workspaces();
        }
    }

    pub(super) fn repair_special_output(&mut self) {
        let Some(visible) = self.visible_special else {
            return;
        };
        if self
            .outputs
            .iter()
            .any(|output| output.id == visible.output)
        {
            return;
        }
        let replacement = self
            .selected_output
            .filter(|selected| self.outputs.iter().any(|output| output.id == *selected))
            .or_else(|| self.outputs.first().map(|output| output.id));
        if let Some(output) = replacement {
            self.show_special_workspace_on(visible.id, output);
        } else {
            self.hide_special_workspace();
        }
    }
}
