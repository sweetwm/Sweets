use smithay::utils::{Logical, Point};

use crate::{desktop::overview::OverviewTile, layout::LayoutRect, shell::ShellState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OverviewScroll {
    Steps(i32),
    Pixels,
    Snap,
}

pub(super) fn center(tile: &OverviewTile, bounds: LayoutRect) -> f64 {
    let rect = tile.projection.tile_logical(bounds);
    rect.loc.y + rect.size.h / 2.0
}

pub(super) fn shift(tiles: &mut [OverviewTile], output: &str, distance: f64) {
    for tile in tiles.iter_mut().filter(|tile| tile.output_name == output) {
        let physical = (distance * tile.projection.output_scale).round() as i32;
        tile.projection.tile.loc.y += physical;
        tile.projection.origin.y += f64::from(physical) / tile.projection.output_scale;
    }
}

pub(in crate::shell) fn metrics(
    tiles: &[OverviewTile],
    output: &str,
    bounds: LayoutRect,
) -> Option<(f64, f64)> {
    let mut peers = tiles.iter().filter(|tile| tile.output_name == output);
    let first = peers.next()?;
    let viewport = first.projection.viewport?;
    let middle = f64::from(viewport.loc.y) + f64::from(viewport.size.h) / 2.0;
    let (count, last) = peers.fold((0, first), |(count, _), tile| (count + 1, tile));
    if count == 0 {
        return None;
    }
    let pitch = (center(last, bounds) - center(first, bounds)) / f64::from(count);
    (pitch > 0.0).then_some(((middle - center(first, bounds)) / pitch, pitch))
}

pub(super) fn align(
    next: &mut [OverviewTile],
    previous: &[OverviewTile],
    output: &str,
    bounds: LayoutRect,
) {
    let Some(selected) = next
        .iter()
        .find(|tile| tile.output_name == output && tile.selected)
    else {
        return;
    };
    let Some(old_selected) = previous
        .iter()
        .find(|tile| tile.output_name == output && tile.selected)
    else {
        return;
    };
    if selected.workspace != old_selected.workspace || old_selected.projection.viewport.is_none() {
        return;
    }
    let Some(viewport) = selected.projection.viewport else {
        return;
    };
    let middle = f64::from(viewport.loc.y) + f64::from(viewport.size.h) / 2.0;
    let relative = |tile: &OverviewTile| {
        let old_middle = tile.projection.viewport.map_or(middle, |clip| {
            f64::from(clip.loc.y) + f64::from(clip.size.h) / 2.0
        });
        tile.projection.origin.y
            + f64::from(tile.projection.source.size.1) * tile.projection.scale / 2.0
            - old_middle
    };
    let anchor = previous
        .iter()
        .filter(|tile| tile.output_name == output)
        .filter(|tile| {
            next.iter()
                .any(|next| next.output_name == output && next.workspace == tile.workspace)
        })
        .min_by(|a, b| relative(a).abs().total_cmp(&relative(b).abs()));
    let Some(anchor) = anchor else {
        return;
    };
    let Some(new_anchor) = next
        .iter()
        .find(|tile| tile.output_name == output && tile.workspace == anchor.workspace)
    else {
        return;
    };
    let distance = relative(anchor) + middle - center(new_anchor, bounds);
    let mut peers = next.iter().filter(|tile| tile.output_name == output);
    let Some(first) = peers.next() else {
        return;
    };
    let last = peers.next_back().unwrap_or(first);
    shift(
        next,
        output,
        distance.clamp(
            middle - center(last, bounds),
            middle - center(first, bounds),
        ),
    );
}

impl ShellState {
    pub(crate) fn overview_scrolling(&self) -> bool {
        self.overview_open() && self.overview_style() == sweets_config::OverviewStyle::Scrolling
    }

    pub(crate) fn scroll_overview(
        &mut self,
        point: Point<f64, Logical>,
        request: OverviewScroll,
        pixels: f64,
    ) -> bool {
        if !self.overview_scrolling() || self.overview_is_driven() || !pixels.is_finite() {
            return false;
        }
        let Some((output, bounds)) =
            self.overview_outputs()
                .into_iter()
                .find_map(|(name, bounds, _)| {
                    smithay::utils::Rectangle::<i32, Logical>::new(
                        bounds.location.into(),
                        bounds.size.into(),
                    )
                    .to_f64()
                    .contains(point)
                    .then(|| (name.to_owned(), bounds))
                })
        else {
            return false;
        };
        let mut target = self.overview_grid();
        if request == OverviewScroll::Pixels
            && self.overview_progress(&output, false) >= 1.0
            && self.overview_viewport_is_timed()
            && let Some(accepted) = self.presented_overview()
        {
            align(&mut target, &accepted, &output, bounds);
        }
        let Some((position, pitch)) = metrics(&target, &output, bounds) else {
            return true;
        };
        let count = target
            .iter()
            .filter(|tile| tile.output_name == output)
            .count();
        let next = match request {
            OverviewScroll::Steps(steps) => position + f64::from(steps),
            OverviewScroll::Pixels => position + pixels / pitch,
            OverviewScroll::Snap => position.round(),
        }
        .clamp(0.0, count.saturating_sub(1) as f64);
        let distance = (position - next) * pitch;
        if distance.abs() < 0.0001 {
            return true;
        }
        let before = target
            .iter()
            .find(|tile| tile.output_name == output)
            .map(|tile| tile.projection);
        shift(&mut target, &output, distance);
        if target
            .iter()
            .find(|tile| tile.output_name == output)
            .map(|tile| tile.projection)
            == before
        {
            return true;
        }
        self.queue_overview_viewport(target, request == OverviewScroll::Pixels);
        true
    }
}

impl ShellState {
    pub(in crate::shell) fn reveal_overview_selection(&mut self) {
        if !self.overview_scrolling() || self.overview_drag.is_some() {
            return;
        }
        let Some(output) = self.desktop.selected_output_name().map(str::to_owned) else {
            return;
        };
        let Some(bounds) = self.desktop.overview_output_bounds(&output) else {
            return;
        };
        let mut target = self.overview_grid();
        let Some(tile) = target
            .iter()
            .find(|tile| tile.output_name == output && tile.selected)
        else {
            return;
        };
        let Some(clip) = tile.projection.viewport else {
            return;
        };
        let slot = tile.projection.tile_logical(bounds);
        if clip.to_f64().contains_rect(slot) {
            return;
        }
        let distance = f64::from(clip.loc.y) + f64::from(clip.size.h) / 2.0 - center(tile, bounds);
        shift(&mut target, &output, distance);
        self.queue_overview_viewport(target, false);
    }

    pub(in crate::shell) fn overview_run_drawn(
        &self,
        tiles: Option<&[OverviewTile]>,
        id: crate::desktop::ViewId,
        pending: bool,
    ) -> bool {
        let Some(tile) = tiles.and_then(|tiles| tiles.iter().find(|tile| tile.views.contains(&id)))
        else {
            return true;
        };
        let projection = self
            .overview_ghost_projection(id)
            .unwrap_or(tile.projection);
        let Some(clip) = projection.viewport else {
            return true;
        };
        if self.overview_effect_strength(&tile.output_name, tile.workspace, pending) > 0.0 {
            return true;
        }
        let Some(bounds) = self.desktop.overview_output_bounds(&tile.output_name) else {
            return false;
        };
        projection
            .tile_logical(bounds)
            .intersection(clip.to_f64())
            .is_some()
            || self
                .overview_drag
                .as_ref()
                .is_some_and(|drag| drag.view == id)
    }
}
