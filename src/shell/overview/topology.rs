use super::{OverviewPresentation, viewport};
use crate::shell::ShellState;

impl ShellState {
    pub(in crate::shell) fn overview_grid(&self) -> OverviewPresentation {
        let requested = self
            .presentation
            .pending_overview
            .as_ref()
            .and_then(|intent| intent.target.as_ref())
            .or_else(|| {
                self.presentation
                    .overview
                    .as_ref()
                    .map(|motion| &motion.grid)
            });
        if self.overview_scrolling()
            && let Some(drag) = &self.overview_drag
        {
            return requested
                .or_else(|| self.settled_overview())
                .unwrap_or(&drag.tiles)
                .clone();
        }
        let config = self.overview.with_style(self.overview_style());
        let mut next = self
            .overview_scales
            .iter()
            .flat_map(|(name, scale)| self.desktop.overview_tiles(name, *scale, config))
            .collect::<Vec<_>>();
        if self.overview_scrolling() {
            let previous = requested.or_else(|| self.settled_overview());
            if let Some(previous) = previous {
                for (name, bounds, _) in self.overview_outputs() {
                    viewport::align(&mut next, previous, name, bounds);
                }
            }
        }
        next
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
