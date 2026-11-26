//! output movement preserves tool membership; explicit workspace movement releases it
use super::{DesktopState, RevealContext, ViewId, visibility::ScratchpadShow};
use crate::desktop::WorkspaceId;

impl DesktopState {
    pub(in crate::desktop) fn move_scratchpad_to_output(
        &mut self,
        view: ViewId,
        target: WorkspaceId,
        follow: bool,
        preserve_position: bool,
    ) -> Option<bool> {
        let workspace = self.workspace_for_view(view)?;
        let index = self
            .scratchpads
            .iter()
            .position(|entry| entry.workspace.id == workspace)?;
        let Some(output) = self.output_id_for_workspace(target.into()) else {
            return Some(false);
        };
        if self.scratchpads[index]
            .host
            .is_some_and(|host| host.output == output && host.workspace == target)
        {
            return Some(false);
        }
        let held = preserve_position
            .then(|| self.view(view).and_then(|view| view.floating_geometry))
            .flatten();
        let context = RevealContext {
            output,
            workspace: target,
            focused: self.focused(),
            special: None,
        };
        if self.scratchpads[index]
            .root
            .is_some_and(|root| self.is_mapped(root))
        {
            self.resolve_scratchpad_conflicts(index, output, ScratchpadShow::Now);
        }
        self.exit_special_over_host(output);
        self.normalize_scratchpad_covers(index);
        // the grab already moved live geometry across the seam. Its pre-grab
        // placement is in the inactive store; do not overwrite it on release
        let saved = preserve_position.then(|| self.scratchpads[index].placements.clone());
        self.rehost_scratchpad(index, context);
        if let Some(saved) = saved {
            self.scratchpads[index].placements = saved;
        }
        if let Some(held) = held
            && let Some(view) = self.views.iter_mut().find(|candidate| candidate.id == view)
        {
            view.floating_geometry = Some(held);
        }
        self.retile_workspace(workspace);
        if follow {
            self.focus(view);
        }
        Some(true)
    }
}
