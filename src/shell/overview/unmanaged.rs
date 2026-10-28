use super::OverviewPresentation;
use crate::{
    desktop::overview::OverviewTile,
    shell::{SceneElement, SceneSurface, ShellState},
};

impl ShellState {
    fn unmanaged_overview_tile<'a>(
        &self,
        surface: &SceneSurface,
        tiles: &'a OverviewPresentation,
    ) -> Option<&'a OverviewTile> {
        let owner = self.unmanaged_x11_owner(&surface.surface);
        tiles.iter().find(|tile| {
            owner.map_or(
                tile.selected && tile.output_name == surface.output_name,
                |owner| tile.views.contains(&owner),
            )
        })
    }

    pub(in crate::shell) fn project_unmanaged_surfaces(
        &self,
        overview: Option<&OverviewPresentation>,
        surfaces: &mut [SceneSurface],
    ) {
        let Some(tiles) = overview else {
            return;
        };
        for surface in surfaces {
            if let Some(tile) = self.unmanaged_overview_tile(surface, tiles) {
                let projection = self
                    .unmanaged_x11_owner(&surface.surface)
                    .and_then(|id| self.overview_ghost_projection(id))
                    .unwrap_or(tile.projection);
                surface.visibility = surface
                    .visibility
                    .map(|visibility| projection.visibility(visibility));
                surface.output_name.clone_from(&tile.output_name);
                surface.exclusive_output = true;
            }
        }
    }

    pub(in crate::shell) fn project_unmanaged_element(
        &self,
        overview: Option<&OverviewPresentation>,
        surface: SceneSurface,
    ) -> SceneElement {
        let Some(tile) = overview.and_then(|tiles| self.unmanaged_overview_tile(&surface, tiles))
        else {
            return SceneElement::Surface(surface);
        };
        let projection = self
            .unmanaged_x11_owner(&surface.surface)
            .and_then(|id| self.overview_ghost_projection(id))
            .unwrap_or(tile.projection);
        SceneElement::Projected(Box::new(crate::shell::SceneProjectedRun {
            role: crate::shell::ProjectionRole::Workspace,
            output_name: tile.output_name.clone(),
            projection,
            elements: vec![SceneElement::Surface(surface)],
        }))
    }
}
