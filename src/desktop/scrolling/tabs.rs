//! Tab policy over the strip's authoritative raw column runs.
use crate::desktop::{DesktopState, ViewId};

impl DesktopState {
    pub(in crate::desktop) fn toggle_strip_group(&mut self, id: ViewId) -> bool {
        let Some(position) = self.strip_position(id) else {
            return false;
        };
        let run = &position.runs[position.column];
        let grouped = self.view(id).is_some_and(|view| view.group.is_some());
        let group = if grouped {
            None
        } else {
            let Some(group) = self.next_group() else {
                return false;
            };
            Some(group)
        };
        let Some(members) = self
            .workspace(position.workspace)
            .map(|record| record.tiled_order[run.start..=run.end].to_vec())
        else {
            return false;
        };
        for member in members {
            if let Some(view) = self.views.iter_mut().find(|view| view.id == member) {
                view.group = group;
                // Untoggling restores a stack in the same column, including dormant tabs.
                view.column = Some(run.column);
            }
        }
        self.retile_workspace(position.workspace);
        self.reveal_view(id);
        true
    }
}
