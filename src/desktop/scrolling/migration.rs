use crate::desktop::{DesktopState, WorkspaceId, WorkspaceRef, workspace};

impl DesktopState {
    pub(crate) fn column_workspace_target(&self, target: WorkspaceId) -> Option<WorkspaceId> {
        let current = self.focused()?;
        let source = self.workspace_for_view(current)?;
        if source.is_special() || self.is_pinned(current) || !self.is_on_a_strip(current) {
            tracing::debug!(
                "workspace column move refused a special, pinned or non-scrolling source"
            );
            return None;
        }
        let preferred = self
            .output_id_for_workspace(source)
            .or_else(|| source.numbered().and_then(WorkspaceId::output))
            .or(self.selected_output);
        let target = self.resolve_workspace_request(target, preferred)?;
        (source != WorkspaceRef::Numbered(target)).then_some(target)
    }

    pub(crate) fn move_focused_column_to_workspace(
        &mut self,
        target: WorkspaceId,
        follow: bool,
    ) -> bool {
        let Some(target) = self.column_workspace_target(target) else {
            return false;
        };
        let Some((current, position)) = self.focused_strip_position("workspace_move_column") else {
            return false;
        };
        let column = position.runs[position.column].column;
        let entry = workspace::TiledEntry::Column(column);
        if !self.move_view_between_workspaces_at(
            current,
            target.into(),
            None,
            entry,
            workspace::FloatingMigration::Translate,
        ) {
            return false;
        }
        self.reveal_view(current);
        if follow {
            self.switch_workspace(target);
        }
        true
    }
}
