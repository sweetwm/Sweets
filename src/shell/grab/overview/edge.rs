use std::time::Duration;

use crate::shell::{ShellState, overview::OverviewScroll};

#[derive(Default)]
pub(in crate::shell) struct EdgeScroll {
    band: Option<(String, i32)>,
    entered: Option<Duration>,
    sampled: Option<Duration>,
    residual: f64,
}

impl ShellState {
    pub(super) fn overview_edge(&self, output: &str) -> Option<(i32, f64, f64)> {
        if !self.overview_scrolling() || self.overview_drag.is_none() {
            return None;
        }
        let point = self.overview_pointer?;
        let tiles = self.presented_overview()?;
        let tile = tiles.iter().find(|tile| tile.output_name == output)?;
        let clip = tile.projection.viewport?.to_f64();
        let bounds = self.desktop.overview_output_bounds(output)?;
        let slot = tile.projection.tile_logical(bounds);
        if !clip.contains(point) || point.x < slot.loc.x || point.x >= slot.loc.x + slot.size.w {
            return None;
        }
        let band = 48.0_f64.min(clip.size.h / 2.0);
        let depth = if point.y < clip.loc.y + band {
            -(clip.loc.y + band - point.y) / band
        } else if point.y > clip.loc.y + clip.size.h - band {
            (point.y - (clip.loc.y + clip.size.h - band)) / band
        } else {
            return None;
        };
        let requested = self.overview_grid();
        let (position, pitch) =
            crate::shell::overview::viewport::metrics(&requested, output, bounds)?;
        let end = requested
            .iter()
            .filter(|tile| tile.output_name == output)
            .count()
            .saturating_sub(1) as f64;
        let epsilon = 0.51 / (tile.projection.output_scale * pitch);
        if (depth < 0.0 && position <= epsilon) || (depth > 0.0 && position >= end - epsilon) {
            return None;
        }
        Some((
            if depth < 0.0 { -1 } else { 1 },
            depth.abs().min(1.0),
            pitch,
        ))
    }

    pub(super) fn observe_overview_edge(&mut self) {
        let band = self
            .overview_outputs()
            .into_iter()
            .find_map(|(name, _, _)| {
                self.overview_edge(name)
                    .map(|(direction, _, _)| (name.to_owned(), direction))
            });
        if let Some(drag) = &mut self.overview_drag
            && drag.edge.band != band
        {
            drag.edge = EdgeScroll::default();
        }
    }

    pub(in crate::shell) fn overview_edge_paces(&self, output: &str) -> bool {
        self.overview_edge(output).is_some()
    }

    pub(in crate::shell) fn advance_overview_edge(&mut self, output: &str, at: Duration) {
        let candidate = self.overview_edge(output);
        let scale = self
            .overview_scales
            .iter()
            .find(|(name, _)| name == output)
            .map_or(1.0, |(_, scale)| *scale);
        let Some(drag) = &mut self.overview_drag else {
            return;
        };
        let Some((direction, depth, pitch)) = candidate else {
            if drag
                .edge
                .band
                .as_ref()
                .is_some_and(|(name, _)| name == output)
            {
                drag.edge = EdgeScroll::default();
            }
            return;
        };
        let band = (output.to_owned(), direction);
        if drag.edge.band.as_ref() != Some(&band) {
            drag.edge = EdgeScroll {
                band: Some(band),
                entered: Some(at),
                sampled: Some(at),
                residual: 0.0,
            };
            return;
        }
        let elapsed = at.saturating_sub(drag.edge.sampled.unwrap_or(at));
        drag.edge.sampled = Some(at);
        if at.saturating_sub(drag.edge.entered.unwrap_or(at)) < Duration::from_millis(200) {
            return;
        }
        let pixels =
            f64::from(direction) * depth * pitch * 2.0 * elapsed.as_secs_f64() + drag.edge.residual;
        let whole = (pixels * scale).trunc() / scale;
        drag.edge.residual = pixels - whole;
        if whole == 0.0 {
            return;
        }
        if let Some(point) = self.overview_pointer {
            self.scroll_overview(point, OverviewScroll::Pixels, whole);
        }
    }
}
