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
                surface.visibility = surface
                    .visibility
                    .map(|visibility| tile.projection.visibility(visibility));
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
        SceneElement::Projected(Box::new(super::SceneProjectedRun {
            output_name: tile.output_name.clone(),
            projection: tile.projection,
            elements: vec![SceneElement::Surface(surface)],
        }))
    }
}
