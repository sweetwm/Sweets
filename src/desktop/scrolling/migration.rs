use sweets_config::ColumnOutputTarget;

use crate::desktop::{DesktopState, OutputId, ViewId, WorkspaceId, WorkspaceRef, workspace};

pub(crate) struct ColumnOutputMove {
    view: ViewId,
    source: WorkspaceRef,
    output: OutputId,
    workspace: WorkspaceId,
    pub(crate) members: Vec<ViewId>,
}

impl DesktopState {
    pub(crate) fn plan_column_output_move(
        &self,
        target: &ColumnOutputTarget,
    ) -> Option<(&str, ColumnOutputMove)> {
        let output = match target {
            ColumnOutputTarget::Direction(direction) => self.adjacent_output((*direction).into()),
            ColumnOutputTarget::Cycle(direction) => self.cycled_output((*direction).into()),
            ColumnOutputTarget::Monitor(selector) => self
                .output_matching(selector)
                .and_then(|name| self.outputs.iter().find(|output| output.name == name))
                .map(|output| output.id),
        }?;
        if self.selected_output == Some(output) {
            return None;
        }
        let workspace = self.column_output_workspace(output)?;
        let view = self.focused()?;
        let source = self.workspace_for_view(view)?;
        if self.column_workspace_target(workspace) != Some(workspace) {
            return None;
        }
        let order = &self.workspace(source)?.tiled_order;
        let index = order.iter().position(|member| *member == view)?;
        let run = self
            .raw_column_runs(order)
            .into_iter()
            .find(|run| (run.start..=run.end).contains(&index))?;
        let name = &self.outputs.iter().find(|record| record.id == output)?.name;
        Some((
            name,
            ColumnOutputMove {
                view,
                source,
                output,
                workspace,
                members: order.get(run.start..=run.end)?.to_vec(),
            },
        ))
    }

    pub(crate) fn column_output_move_is_current(&self, plan: &ColumnOutputMove) -> bool {
        self.focused() == Some(plan.view)
            && self.workspace_for_view(plan.view) == Some(plan.source)
            && self.is_on_a_strip(plan.view)
            && self.column_output_workspace(plan.output) == Some(plan.workspace)
    }

    pub(crate) fn move_focused_column_to_output(&mut self, plan: &ColumnOutputMove) -> bool {
        if !self.move_focused_column_to_workspace(plan.workspace, true) {
            return false;
        }
        self.remember_focus(plan.workspace.into(), plan.view);
        true
    }

    fn column_output_workspace(&self, output: OutputId) -> Option<WorkspaceId> {
        let workspace = self
            .outputs
            .iter()
            .find(|record| record.id == output)?
            .workspace?;
        if self.fullscreen_for_workspace(workspace.into()).is_some() {
            tracing::debug!(
                ?output,
                "column output move refused a fullscreen destination"
            );
            return None;
        }
        if self.special_output() == Some(output)
            || self.scratchpad_cover_on_output(output).is_some()
        {
            tracing::debug!(?output, "column output move refused a modal destination");
            return None;
        }
        Some(workspace)
    }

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
