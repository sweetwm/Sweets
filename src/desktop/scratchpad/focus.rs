//! dismissal is armed by real managed keyboard focus, never pointer departure
use super::{DesktopState, ScratchpadName, ViewId, WorkspaceRef};

impl DesktopState {
    pub(crate) fn scratchpads_losing_keyboard_focus(
        &mut self,
        next: ViewId,
    ) -> Vec<ScratchpadName> {
        let Some(workspace) = self
            .workspace_for_view(next)
            .filter(|_| self.is_mapped(next))
        else {
            return Vec::new();
        };
        let mut hide = Vec::new();
        for entry in &mut self.scratchpads {
            let entering = workspace == WorkspaceRef::Scratchpad(entry.id);
            if entry.focus_loss_armed
                && !entering
                && entry.host.is_some()
                && entry
                    .definition
                    .as_ref()
                    .is_some_and(|definition| definition.hide_on_focus_loss())
            {
                hide.push(entry.name.clone());
            }
            entry.focus_loss_armed = entering && entry.host.is_some();
        }
        hide
    }

    pub(super) fn scratchpad_focus_target(&self, index: usize) -> Option<ViewId> {
        self.scratchpads[index]
            .workspace
            .focused
            .filter(|id| self.is_focusable(*id) && !self.is_closing(*id))
            .or(self.scratchpads[index].root)
    }

    pub(in crate::desktop) fn hide_scratchpad_at(&mut self, index: usize) -> bool {
        self.normalize_scratchpad_covers(index);
        let entry = &mut self.scratchpads[index];
        let changed = entry.host.take().is_some() | entry.reveal.take().is_some();
        if self.focused_scratchpad == Some(entry.id) {
            self.focused_scratchpad = None;
        }
        changed
    }

    pub(in crate::desktop) fn scratchpad_descendant_of(
        &self,
        child: ViewId,
        ancestor: ViewId,
    ) -> bool {
        self.is_scratchpad(child) && self.view_descends_from(child, ancestor)
    }

    pub(in crate::desktop) fn scratchpad_cover_on_output(
        &self,
        output: super::OutputId,
    ) -> Option<ViewId> {
        self.scratchpad_refs()
            .filter(|workspace| self.output_id_for_workspace(*workspace) == Some(output))
            .filter_map(|workspace| self.cover_for_workspace(workspace))
            .max_by_key(|id| self.view(*id).map_or(0, |view| view.floating_raise))
    }

    pub(in crate::desktop) fn scratchpad_cover_obscuring(&self, id: ViewId) -> Option<ViewId> {
        let workspace = self.workspace_for_view(id)?;
        workspace.numbered()?;
        self.scratchpad_cover_on_output(self.output_id_for_workspace(workspace)?)
    }

    pub(in crate::desktop) fn normalize_scratchpad_covers(&mut self, index: usize) {
        let workspace = self.scratchpads[index].workspace.id;
        for view in self
            .views
            .iter_mut()
            .filter(|view| view.workspace == workspace)
        {
            view.presentation = crate::desktop::ViewPresentation::Normal;
        }
        self.scratchpads[index].focus_loss_armed = false;
    }
}
