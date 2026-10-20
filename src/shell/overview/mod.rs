//! The overview's held projection, chrome and pointer selection.

mod blur;
mod chrome;
mod join;
mod navigation;
mod numbers;
pub(super) use numbers::OverviewNumbers;
mod spill;
#[cfg(test)]
mod tests;
mod topology;
pub(in crate::shell) mod transition;
mod unmanaged;
mod visibility;
pub(super) use chrome::OverviewVisuals;

use smithay::utils::{Logical, Point};

use super::{SceneElement, ShellState};
use crate::desktop::{
    ViewId, WorkspaceId,
    overview::{OverviewTile, TileProjection},
};

pub(in crate::shell) type OverviewPresentation = Vec<OverviewTile>;

#[derive(Clone)]
pub(crate) struct SceneProjectedRun {
    pub(crate) output_name: String,
    pub(crate) projection: TileProjection,
    pub(crate) elements: Vec<SceneElement>,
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

    pub(crate) fn set_overview_output_scales(&mut self, scales: Vec<(String, f64)>) {
        self.overview_scales = scales;
    }

    pub(crate) fn replace_overview_config(&mut self, config: sweets_config::OverviewConfig) {
        self.settle_overview_transition();
        self.capture_resize_presentation();
        self.overview = config;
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

    pub(crate) fn toggle_overview(&mut self) -> bool {
        if self.floating_resize.is_some()
            || self.tiled_resize.is_some()
            || self.desktop.dragged_view().is_some()
        {
            tracing::debug!("overview toggle refused during direct manipulation");
            return false;
        }
        self.capture_resize_presentation();
        let open = !self.overview_open();
        if open && self.desktop.special_workspace_visible() {
            self.desktop.hide_special_workspace();
        }
        self.desktop.set_overview_open(open);
        self.queue_overview_transition(open);
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.deliver_keyboard_focus();
        tracing::debug!(open, "changed overview state");
        true
    }

    pub(crate) fn close_overview_for_lock(&mut self) {
        self.settle_overview_transition();
        if self.overview_open() {
            self.capture_resize_presentation();
            self.desktop.set_overview_open(false);
            self.stage_resize_transaction();
        }
    }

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
        self.project_overview_tile(tile, elements, start, purpose);
    }

    pub(in crate::shell) fn project_outgoing_run(
        &self,
        overview: Option<&OverviewPresentation>,
        outgoing: &super::OutgoingPresentation,
        elements: &mut Vec<SceneElement>,
        start: usize,
        purpose: crate::capture::ScenePurpose,
    ) {
        let Some(tiles) = overview else {
            return;
        };
        let tile = outgoing
            .overview_tile
            .as_ref()
            .and_then(|(output, workspace)| {
                tiles
                    .iter()
                    .find(|tile| tile.output_name == *output && tile.workspace == *workspace)
            })
            .or_else(|| {
                tiles
                    .iter()
                    .find(|tile| tile.views.contains(&outgoing.view_id()))
            });
        if let Some(tile) = tile {
            self.project_overview_tile(tile, elements, start, purpose);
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
        let tiles = self.presented_overview()?;
        let tile = tiles.iter().find(|tile| {
            self.desktop
                .overview_output_bounds(&tile.output_name)
                .is_some_and(|bounds| tile.projection.tile_logical(bounds).contains(point))
        })?;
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
