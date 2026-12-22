use crate::{
    desktop::{DesktopState, OutputId, WorkspaceId},
    layout::LayoutRect,
};

/// A pointer position with either desktop or explicitly projected workspace ownership.
#[derive(Clone, Copy)]
pub(crate) struct MovePoint {
    pub(crate) location: (f64, f64),
    destination: Option<(OutputId, WorkspaceId)>,
}

impl From<(f64, f64)> for MovePoint {
    fn from(location: (f64, f64)) -> Self {
        Self {
            location,
            destination: None,
        }
    }
}

impl MovePoint {
    pub(crate) fn projected_workspace(self) -> Option<WorkspaceId> {
        self.destination.map(|(_, workspace)| workspace)
    }
}

impl DesktopState {
    pub(crate) fn projected_move_point(
        &self,
        output: &str,
        workspace: WorkspaceId,
        location: (f64, f64),
    ) -> Option<MovePoint> {
        let output = self.outputs.iter().find(|record| record.name == output)?.id;
        if !self.workspace_pin_allows_output(workspace, output) {
            tracing::debug!(
                ?workspace,
                ?output,
                "projected move refused by workspace monitor pin"
            );
            return None;
        }
        self.workspace_enabled(workspace).then_some(MovePoint {
            location,
            destination: Some((output, workspace)),
        })
    }

    pub(in crate::desktop) fn move_destination(
        &self,
        point: MovePoint,
    ) -> Option<(OutputId, WorkspaceId, LayoutRect)> {
        match point.destination {
            None => self.output_workspace_at(point.location),
            Some((output, workspace)) => {
                let record = self.outputs.iter().find(|record| record.id == output)?;
                self.workspace_enabled(workspace).then_some((
                    output,
                    workspace,
                    self.bounds_for_workspace(workspace.into())
                        .unwrap_or(record.work_area),
                ))
            }
        }
    }
}
