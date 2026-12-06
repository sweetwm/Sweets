use smithay::utils::{Logical, Rectangle};

use super::{OverviewPresentation, OverviewTile, join};
use crate::{
    desktop::{ViewId, overview::TileProjection},
    layout::LayoutRect,
    shell::{ProjectionRole, SceneElement, SceneProjectedRun, ShellState},
};

pub(super) fn expand_drag_source(
    mut projection: TileProjection,
    bounds: Rectangle<i32, Logical>,
) -> TileProjection {
    let source = Rectangle::new(
        projection.source.location.into(),
        projection.source.size.into(),
    )
    .merge(bounds);
    // include popups and shadows without moving the grab point
    projection.origin = projection.forward(source.loc.to_f64());
    projection.source = LayoutRect::new(source.loc.into(), source.size.into());
    projection
}

pub(super) fn drag_run(
    output_name: String,
    projection: TileProjection,
    elements: Vec<SceneElement>,
) -> SceneElement {
    let projection = elements
        .iter()
        .filter_map(|element| match element {
            SceneElement::Surface(surface) => super::spill::surface_bounds(surface),
            SceneElement::Border(border) => Some(border.geometry),
            SceneElement::Text(text) => Some(text.clip),
            SceneElement::Damage(damage) => Some(damage.geometry),
            _ => None,
        })
        .fold(projection, expand_drag_source);
    let bounds = projection.visibility(Rectangle::new(
        projection.source.location.into(),
        projection.source.size.into(),
    ));
    SceneElement::Projected(Box::new(SceneProjectedRun {
        role: ProjectionRole::OverviewDrag { bounds },
        output_name,
        projection,
        elements,
    }))
}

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
        if let Some(projection) = self.overview_ghost_projection(id) {
            let mut tile = tile.clone();
            tile.projection = projection;
            join::append(
                &tile,
                elements,
                start,
                &[],
                self.overview_effect_strength(
                    &tile.output_name,
                    tile.workspace,
                    !purpose.may_block(),
                ),
                true,
            );
        } else {
            self.project_overview_tile(tile, elements, start, purpose);
        }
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
            join::append(&tile, elements, start, &[], 0.0, false);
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
            false,
        );
    }
}
