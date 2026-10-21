use super::{OverviewPresentation, OverviewTile, join};
use crate::{
    desktop::ViewId,
    shell::{SceneElement, ShellState},
};

impl ShellState {
    pub(in crate::shell) fn project_view_run(
        &self,
        overview: Option<&OverviewPresentation>,
        id: ViewId,
        elements: &mut Vec<SceneElement>,
        start: usize,
        purpose: crate::capture::ScenePurpose,
    ) {
        let Some(tile) =
            overview.and_then(|tiles| tiles.iter().find(|tile| tile.views.contains(&id)))
        else {
            return;
        };
        let mut tile = tile.clone();
        if let Some(projection) = self.overview_ghost_projection(id) {
            tile.projection = projection;
        }
        self.project_overview_tile(&tile, elements, start, purpose);
    }

    pub(in crate::shell) fn project_overview_hint(
        &self,
        overview: Option<&OverviewPresentation>,
        id: ViewId,
        elements: &mut Vec<SceneElement>,
        start: usize,
        purpose: crate::capture::ScenePurpose,
    ) {
        if let Some(tile) =
            overview.and_then(|tiles| tiles.iter().find(|tile| tile.views.contains(&id)))
        {
            self.project_overview_tile(tile, elements, start, purpose);
        }
    }

    pub(in crate::shell) fn project_outgoing_run(
        &self,
        overview: Option<&OverviewPresentation>,
        outgoing: &crate::shell::OutgoingPresentation,
        elements: &mut Vec<SceneElement>,
        start: usize,
        purpose: crate::capture::ScenePurpose,
    ) {
        let Some(tiles) = overview else {
            return;
        };
        let tile = outgoing
            .overview_tile
            .as_ref()
            .and_then(|(output, workspace)| {
                tiles
                    .iter()
                    .find(|tile| tile.output_name == *output && tile.workspace == *workspace)
            })
            .or_else(|| {
                tiles
                    .iter()
                    .find(|tile| tile.views.contains(&outgoing.view_id()))
            });
        if let Some(tile) = tile {
            self.project_overview_tile(tile, elements, start, purpose);
        }
    }

    fn project_overview_tile(
        &self,
        tile: &OverviewTile,
        elements: &mut Vec<SceneElement>,
        start: usize,
        purpose: crate::capture::ScenePurpose,
    ) {
        let outputs = self.overview_outputs();
        join::append(
            tile,
            elements,
            start,
            &outputs,
            self.overview_effect_strength(&tile.output_name, tile.workspace, !purpose.may_block()),
        );
    }
}
