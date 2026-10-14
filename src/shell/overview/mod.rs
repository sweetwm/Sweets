//! The overview's held projection, chrome and pointer selection.

mod chrome;
#[cfg(test)]
mod tests;
mod topology;
mod unmanaged;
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
        self.capture_resize_presentation();
        self.overview = config;
        self.stage_resize_transaction();
    }

    pub(in crate::shell) fn current_overview_presentation(&self) -> Option<OverviewPresentation> {
        self.overview_open().then(|| self.overview_grid())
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
        self.stage_resize_transaction();
        self.sync_toplevel_configures();
        self.deliver_keyboard_focus();
        tracing::debug!(open, "changed overview state; tile blur is omitted");
        true
    }

    pub(crate) fn close_overview_for_lock(&mut self) {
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
    ) {
        let Some(tile) =
            overview.and_then(|tiles| tiles.iter().find(|tile| tile.views.contains(&id)))
        else {
            return;
        };
        let mut run = elements.split_off(start);
        run.retain(|element| {
            !matches!(element, SceneElement::Blur(_) | SceneElement::DimAround(_))
        });
        for element in &mut run {
            match element {
                SceneElement::Surface(surface) => {
                    surface.protocol_blur = None;
                }
                SceneElement::CloseFade(close) => close.effects.clear(),
                _ => {}
            }
        }
        elements.push(SceneElement::Projected(Box::new(SceneProjectedRun {
            output_name: tile.output_name.clone(),
            projection: tile.projection,
            elements: run,
        })));
    }

    pub(in crate::shell) fn overview_chrome(
        &mut self,
        overview: Option<&OverviewPresentation>,
    ) -> Vec<SceneElement> {
        let Some(tiles) = overview else {
            return Vec::new();
        };
        let mut elements = self
            .overview_visuals
            .elements(tiles, self.overview, &self.desktop);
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
                    .and_then(|dim| dim.at(1.0)),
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

    pub(in crate::shell) fn project_scene_surfaces(
        &self,
        overview: Option<&OverviewPresentation>,
        id: ViewId,
        scene: &mut [super::SceneSurface],
    ) {
        let Some(tiles) = overview else {
            return;
        };
        for surface in scene {
            let Some(tile) = tiles.iter().find(|tile| tile.views.contains(&id)) else {
                continue;
            };
            let visibility = surface.visibility.or(surface.clip).unwrap_or_else(|| {
                smithay::utils::Rectangle::new(
                    tile.projection.source.location.into(),
                    tile.projection.source.size.into(),
                )
            });
            surface.visibility = Some(tile.projection.visibility(visibility));
            surface.output_name.clone_from(&tile.output_name);
            surface.exclusive_output = true;
        }
    }
}
