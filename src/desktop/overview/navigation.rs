use super::OverviewTile;
use crate::{
    desktop::{DesktopState, Direction, ViewId},
    layout::LayoutRect,
};

struct Candidate<'a> {
    tile: &'a OverviewTile,
    view: Option<ViewId>,
    rectangle: LayoutRect,
}

impl DesktopState {
    /// ranks the destination grid, preferring local in-line targets before monitor crossing
    pub(crate) fn overview_focus_target<'a>(
        &self,
        direction: Direction,
        tiles: &'a [OverviewTile],
        geometry: &[(ViewId, LayoutRect)],
        cross_monitor: bool,
    ) -> Option<(&'a OverviewTile, Option<ViewId>)> {
        let output = self.selected_output_name()?;
        let selected = tiles
            .iter()
            .find(|tile| tile.output_name == output && tile.selected)?;
        let candidates = self.overview_candidates(tiles, geometry);
        let current = candidates.iter().find(|candidate| {
            candidate.tile.output_name == output
                && candidate.tile.workspace == selected.workspace
                && candidate.view == self.focused()
        });
        let rectangle = current
            .map(|current| current.rectangle)
            .or_else(|| self.overview_tile_rectangle(selected))?;
        let neighbor = |output: &str| {
            candidates
                .iter()
                .filter(|candidate| candidate.tile.output_name == output)
                .filter_map(|candidate| {
                    let rank = direction.rank(rectangle, candidate.rectangle)?;
                    let recency =
                        std::cmp::Reverse(candidate.view.and_then(|view| self.focus_mark(view)));
                    Some(((rank, recency), candidate))
                })
                .min_by_key(|(rank, _)| *rank)
        };
        let local = neighbor(output);
        let target = if local.is_some_and(|((rank, _), _)| !rank.0) {
            local
        } else {
            cross_monitor
                .then(|| self.adjacent_output(direction))
                .flatten()
                .and_then(|id| self.outputs.iter().find(|output| output.id == id))
                .and_then(|output| neighbor(&output.name))
                .or(local)
        }?;
        Some((target.1.tile, target.1.view))
    }

    fn overview_candidates<'a>(
        &self,
        tiles: &'a [OverviewTile],
        geometry: &[(ViewId, LayoutRect)],
    ) -> Vec<Candidate<'a>> {
        let mut candidates = Vec::new();
        for tile in tiles {
            let start = candidates.len();
            for view in tile.views.iter().copied().filter(|view| {
                self.is_visible(*view)
                    && self.view(*view).is_some_and(|view| view.closing.is_none())
            }) {
                let Some((_, rectangle)) = geometry.iter().find(|(id, _)| *id == view) else {
                    continue;
                };
                let projected = tile.projection.visibility(smithay::utils::Rectangle::new(
                    rectangle.location.into(),
                    rectangle.size.into(),
                ));
                if projected.size.w > 0 && projected.size.h > 0 {
                    candidates.push(Candidate {
                        tile,
                        view: Some(view),
                        rectangle: LayoutRect::new(projected.loc.into(), projected.size.into()),
                    });
                }
            }
            if candidates.len() == start
                && let Some(rectangle) = self.overview_tile_rectangle(tile)
            {
                candidates.push(Candidate {
                    tile,
                    view: None,
                    rectangle,
                });
            }
        }
        candidates
    }

    fn overview_tile_rectangle(&self, tile: &OverviewTile) -> Option<LayoutRect> {
        let bounds = self.overview_output_bounds(&tile.output_name)?;
        let rectangle = tile.projection.tile_logical(bounds).to_i32_round();
        Some(LayoutRect::new(rectangle.loc.into(), rectangle.size.into()))
    }
}
