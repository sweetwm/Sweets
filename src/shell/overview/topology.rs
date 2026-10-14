use super::OverviewPresentation;
use crate::shell::ShellState;

impl ShellState {
    pub(in crate::shell) fn overview_grid(&self) -> OverviewPresentation {
        self.overview_scales
            .iter()
            .flat_map(|(name, scale)| self.desktop.overview_tiles(name, *scale, self.overview))
            .collect()
    }

    pub(in crate::shell) fn reanchor_overview(
        &self,
        source: &OverviewPresentation,
    ) -> OverviewPresentation {
        let mut kept = Vec::new();
        let mut displaced = Vec::new();
        for tile in source {
            let output = self.desktop.overview_output_bounds(&tile.output_name).zip(
                self.overview_scales
                    .iter()
                    .find(|(name, _)| name == &tile.output_name)
                    .map(|(_, scale)| *scale),
            );
            let Some((bounds, scale)) = output else {
                displaced.extend(tile.views.iter().copied());
                continue;
            };
            let mut tile = tile.clone();
            tile.projection = tile.projection.reanchored(bounds, scale);
            kept.push(tile);
        }
        if displaced.is_empty() {
            return kept;
        }
        for mut arrival in self.overview_grid() {
            arrival.views.retain(|view| displaced.contains(view));
            if arrival.views.is_empty() {
                continue;
            }
            if let Some(tile) = kept.iter_mut().find(|tile| {
                tile.output_name == arrival.output_name && tile.workspace == arrival.workspace
            }) {
                tile.views.extend(arrival.views);
            } else {
                kept.push(arrival);
            }
        }
        kept
    }
}
