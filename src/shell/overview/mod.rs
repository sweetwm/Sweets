//! The overview's held projection, chrome and pointer selection.

mod axis;
mod blur;
mod chrome;
mod dnd;
mod hints;
pub(super) use hints::{HintRasters, OverviewHints};
mod join;
mod navigation;
mod numbers;
mod projection;
pub(super) use numbers::OverviewNumbers;
mod spill;
#[cfg(test)]
mod tests;
mod topology;
pub(in crate::shell) mod transition;
mod unmanaged;
pub(in crate::shell) mod viewport;
mod visibility;
pub(in crate::shell) use axis::ScrollInput;
pub(super) use chrome::OverviewVisuals;
pub(crate) use viewport::OverviewScroll;

use smithay::utils::{Logical, Point};
use sweets_config::OverviewStyle;

use super::{SceneElement, ShellState};
use crate::desktop::{ViewId, WorkspaceId, overview::OverviewTile};

pub(in crate::shell) type OverviewPresentation = Vec<OverviewTile>;

pub(super) struct OverviewDeparture {
    pub(super) output_name: String,
    pub(super) workspace: crate::desktop::WorkspaceId,
    pub(super) projection: crate::desktop::overview::TileProjection,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewHit {
    pub(crate) output_name: String,
    pub(crate) workspace: WorkspaceId,
    pub(crate) view: Option<ViewId>,
}

#[derive(Debug)]
enum OverviewAnimationRefusal {
    ProjectionOwnsPresentation,
}

pub(in crate::shell) fn move_view_to_tile(
    tiles: &mut OverviewPresentation,
    view: ViewId,
    output: &str,
    workspace: WorkspaceId,
) {
    if !tiles
        .iter()
        .any(|tile| tile.output_name == output && tile.workspace == workspace)
    {
        return;
    }
    for tile in tiles {
        tile.views.retain(|candidate| *candidate != view);
        if tile.output_name == output && tile.workspace == workspace {
            tile.views.push(view);
        }
    }
}

impl ShellState {
    pub(in crate::shell) fn overview_is_settled(&self) -> bool {
        self.overview_open()
            && self.overview_presented()
            && self.presentation.overview.is_none()
            && self.presentation.pending_overview.is_none()
    }

    pub(in crate::shell) fn window_lifecycle_animations_enabled(&self) -> bool {
        if self.overview_is_settled() && self.overview_drag.is_none() {
            return self.animations.enabled();
        }
        self.window_animations_enabled()
    }

    pub(in crate::shell) fn window_animations_enabled(&self) -> bool {
        if self.overview_open() || self.overview_presented() {
            tracing::debug!(reason = ?OverviewAnimationRefusal::ProjectionOwnsPresentation, "window animation refused");
            false
        } else {
            self.animations.enabled()
        }
    }

    pub(crate) fn overview_open(&self) -> bool {
        self.desktop.overview_open()
    }

    fn overview_style(&self) -> OverviewStyle {
        self.presentation
            .overview_style_override
            .unwrap_or(self.overview.style())
    }

    pub(crate) fn set_overview_output_scales(&mut self, scales: Vec<(String, f64)>) {
        self.overview_scales = scales;
    }

    pub(crate) fn replace_overview_config(&mut self, config: sweets_config::OverviewConfig) {
        self.cancel_overview_hints();
        let previous_style = self.overview_style();
        self.settle_overview_transition();
        self.capture_resize_presentation();
        self.forget_overview_scroll();
        self.overview = config;
        if previous_style != self.overview_style() {
            self.clear_settled_overview();
        }
        self.queue_overview_config_rebase();
        self.stage_resize_transaction();
    }

    pub(in crate::shell) fn current_overview_presentation(&self) -> Option<OverviewPresentation> {
        self.overview_open().then(|| {
            let mut tiles = self.overview_grid();
            self.project_overview_drag(&mut tiles);
            tiles
        })
    }

    pub(crate) fn overview_presented(&self) -> bool {
        self.presented_overview_is_open()
    }

    pub(crate) fn set_overview_open(&mut self, open: bool, style: Option<OverviewStyle>) -> bool {
        if open == self.overview_open() {
            return false;
        }
        if self.floating_resize.is_some()
            || self.tiled_resize.is_some()
            || self.desktop.dragged_view().is_some()
        {
            tracing::debug!("overview toggle refused during direct manipulation");
            return false;
        }
        self.cancel_overview_hints();
        let source = self.presented_overview();
        self.capture_resize_presentation();
        if open && self.desktop.special_workspace_visible() {
            self.desktop.hide_special_workspace();
        }
        self.forget_overview_scroll();
        if open {
            self.presentation.overview_style_override = style;
            self.desktop.hide_all_scratchpads();
        }
        self.desktop.set_overview_open(open);
        self.queue_overview_transition(open);
        self.set_overview_source(source);
        if open {
            self.clear_settled_overview();
        }
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.deliver_keyboard_focus();
        tracing::debug!(open, style = ?self.overview_style(), "changed overview state");
        true
    }

    pub(crate) fn close_overview_for_lock(&mut self) {
        self.cancel_overview_hints();
        self.forget_overview_scroll();
        self.settle_overview_transition();
        self.clear_settled_overview();
        if self.overview_open() {
            self.capture_resize_presentation();
            self.desktop.set_overview_open(false);
            self.stage_resize_transaction();
        }
    }

    pub(in crate::shell) fn overview_outputs(&self) -> Vec<(&str, crate::layout::LayoutRect, f64)> {
        self.overview_scales
            .iter()
            .filter_map(|(name, scale)| {
                self.desktop
                    .overview_output_bounds(name)
                    .map(|bounds| (name.as_str(), bounds, *scale))
            })
            .collect()
    }

    pub(in crate::shell) fn overview_chrome(
        &mut self,
        overview: Option<&OverviewPresentation>,
        purpose: crate::capture::ScenePurpose,
    ) -> Vec<SceneElement> {
        let Some(tiles) = overview else {
            return Vec::new();
        };
        let progress = self
            .overview_scales
            .iter()
            .map(|(name, _)| {
                (
                    name.clone(),
                    self.overview_progress(name, !purpose.may_block()),
                )
            })
            .collect::<Vec<_>>();
        let mut elements = self.overview_visuals.elements(
            tiles,
            self.overview,
            &self.desktop,
            self.shadow,
            &progress,
            self.overview_pointer,
        );
        let mut outputs = Vec::new();
        for tile in tiles {
            if outputs.contains(&tile.output_name) {
                continue;
            }
            if let Some(bounds) = self.desktop.overview_output_bounds(&tile.output_name) {
                elements.extend(
                    super::DimAroundRequest::new(
                        sweets_config::DimAround::new(self.overview.backdrop()),
                        &tile.output_name,
                        bounds,
                        false,
                    )
                    .and_then(|dim| {
                        dim.at(self.overview_progress(&tile.output_name, !purpose.may_block()))
                    })
                    .map(|mut element| {
                        if let SceneElement::DimAround(dim) = &mut element {
                            dim.for_overview();
                        }
                        element
                    }),
                );
            }
            outputs.push(tile.output_name.clone());
        }
        elements
    }

    pub(crate) fn overview_hit(&self, point: Point<f64, Logical>) -> Option<OverviewHit> {
        let tile = self.overview_tile_at(point)?;
        let view = tile.projection.inverse_visible(point).and_then(|logical| {
            self.visual_presentation_order()
                .into_iter()
                .filter(|id| tile.views.contains(id))
                .find(|id| {
                    self.window_visual_frame(*id).is_some_and(|frame| {
                        frame
                            .geometry()
                            .outer_rectangle()
                            .to_f64()
                            .contains(logical)
                    })
                })
        });
        Some(OverviewHit {
            output_name: tile.output_name.clone(),
            workspace: tile.workspace,
            view,
        })
    }
}
