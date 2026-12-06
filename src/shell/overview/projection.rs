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
            if outgoing.overview_tile.is_some() {
                elements.truncate(start);
            }
            return;
        };
        let tile = outgoing
            .overview_tile
            .as_ref()
            .and_then(|source| {
                tiles.iter().find(|tile| {
                    tile.output_name == source.output_name && tile.workspace == source.workspace
                })
            })
            .or_else(|| {
                tiles
                    .iter()
                    .find(|tile| tile.views.contains(&outgoing.view_id()))
            });
        if let Some(tile) = tile {
            self.project_overview_tile(tile, elements, start, purpose);
        } else if let Some(source) = &outgoing.overview_tile
            && outgoing.kind().is_closing()
            && let Some((_, bounds, scale)) = self
                .overview_outputs()
                .into_iter()
                .find(|(output, _, _)| *output == source.output_name)
        {
            // an empty tile can disappear at handoff while its last window is still closing
            let tile = OverviewTile {
                output_name: source.output_name.clone(),
                workspace: source.workspace,
                projection: source.projection.reanchored(bounds, scale),
                selected: false,
                views: Vec::new(),
            };
            join::append(&tile, elements, start, &[], 0.0);
        } else if outgoing.overview_tile.is_some() {
            elements.truncate(start);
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
