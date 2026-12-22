//! Workspace ownership and projection into the overview grid.

pub(crate) mod camera;
mod geometry;
mod navigation;
mod strip;
pub(crate) use geometry::{TileProjection, grid};
#[cfg(test)]
mod tests;

use super::{DesktopState, OutputId, WorkspaceId, WorkspaceRef};
use crate::layout::LayoutRect;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewTile {
    pub(crate) output_name: String,
    pub(crate) workspace: WorkspaceId,
    pub(crate) projection: TileProjection,
    pub(crate) selected: bool,
    pub(crate) views: Vec<super::ViewId>,
}

impl DesktopState {
    pub(crate) fn overview_open(&self) -> bool {
        self.overview_open
    }

    pub(crate) fn set_overview_open(&mut self, open: bool) -> bool {
        if self.overview_open == open {
            return false;
        }
        self.overview_open = open;
        true
    }

    pub(super) fn numbered_workspace_owner(&self, workspace: WorkspaceId) -> Option<OutputId> {
        self.output_id_for_workspace(workspace.into())
            .or_else(|| workspace.output())
            .or_else(|| {
                self.workspace_retains_home(workspace)
                    .then(|| {
                        self.workspace(workspace.into())
                            .and_then(|record| record.home_output)
                    })
                    .flatten()
            })
            .filter(|id| self.outputs.iter().any(|output| output.id == *id))
    }

    fn grid_contains(&self, output: OutputId, workspace: WorkspaceId) -> bool {
        if !self.workspace_enabled(workspace)
            || !self.workspace_pin_allows_output(workspace, output)
        {
            return false;
        }
        match self.numbered_workspace_owner(workspace) {
            Some(owner) => owner == output,
            None => !self.workspace_is_occupied(workspace) || self.selected_output == Some(output),
        }
    }

    fn overview_empty_workspace(
        &self,
        output: OutputId,
        selected: Option<WorkspaceId>,
    ) -> Option<WorkspaceId> {
        selected
            .filter(|workspace| {
                self.grid_contains(output, *workspace) && !self.workspace_is_occupied(*workspace)
            })
            .or_else(|| {
                self.workspaces
                    .iter()
                    .filter_map(|record| record.id.numbered())
                    .filter(|workspace| {
                        self.grid_contains(output, *workspace)
                            && !self.workspace_is_occupied(*workspace)
                    })
                    .min_by_key(|workspace| workspace.number())
            })
    }

    pub(super) fn drawn_output_for_workspace(&self, workspace: WorkspaceRef) -> Option<OutputId> {
        self.output_id_for_workspace(workspace).or_else(|| {
            if !self.overview_open {
                return None;
            }
            let workspace = workspace
                .numbered()
                .filter(|workspace| self.workspace_enabled(*workspace))?;
            self.numbered_workspace_owner(workspace)
                .or(self.selected_output)
        })
    }

    pub(crate) fn overview_tiles(
        &self,
        output_name: &str,
        scale: f64,
        config: sweets_config::OverviewConfig,
    ) -> Vec<OverviewTile> {
        let Some(output) = self
            .outputs
            .iter()
            .find(|output| output.name == output_name)
        else {
            return Vec::new();
        };
        let empty_workspace = (config.empty() == sweets_config::OverviewEmpty::One)
            .then(|| self.overview_empty_workspace(output.id, output.workspace))
            .flatten();
        let mut workspaces = self
            .workspaces
            .iter()
            .filter_map(|record| {
                let workspace = record.id.numbered()?;
                if !self.grid_contains(output.id, workspace) {
                    return None;
                }
                if output.workspace != Some(workspace)
                    && !self.workspace_is_occupied(workspace)
                    && match config.empty() {
                        sweets_config::OverviewEmpty::Show => false,
                        sweets_config::OverviewEmpty::Hide => true,
                        sweets_config::OverviewEmpty::One => empty_workspace != Some(workspace),
                    }
                {
                    return None;
                }
                let source = if output.workspace == Some(workspace) {
                    output.bounds
                } else {
                    record
                        .last_full_bounds
                        .or(record.last_bounds)
                        .unwrap_or(output.bounds)
                };
                Some((workspace, source))
            })
            .collect::<Vec<_>>();
        workspaces.sort_by_key(|(workspace, _)| workspace.number());
        let sources = workspaces
            .iter()
            .map(|(_, source)| *source)
            .collect::<Vec<_>>();
        let projections = match config.style() {
            sweets_config::OverviewStyle::Grid => {
                grid(output.work_area, output.bounds, scale, &sources, config)
            }
            sweets_config::OverviewStyle::Scrolling => {
                let position = workspaces
                    .iter()
                    .position(|(id, _)| Some(*id) == output.workspace)
                    .unwrap_or(0);
                strip::strip(
                    output.work_area,
                    output.bounds,
                    scale,
                    &sources,
                    config,
                    position as f64,
                )
            }
        };
        projections
            .into_iter()
            .zip(workspaces)
            .map(|(projection, (workspace, _))| OverviewTile {
                output_name: output_name.to_owned(),
                workspace,
                projection,
                selected: output.workspace == Some(workspace),
                views: self
                    .views
                    .iter()
                    .filter(|view| view.workspace == workspace.into())
                    .map(|view| view.id)
                    .collect(),
            })
            .collect()
    }

    pub(crate) fn overview_output_bounds(&self, name: &str) -> Option<LayoutRect> {
        self.outputs
            .iter()
            .find(|output| output.name == name)
            .map(|output| output.bounds)
    }
}
