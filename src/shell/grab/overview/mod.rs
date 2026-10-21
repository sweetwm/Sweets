mod edge;

use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::{
    desktop::{GrabKind, MovePoint, ViewId, overview::OverviewTile},
    shell::{ShellState, WindowGrabSource, WindowGrabStart, overview::OverviewPresentation},
};

pub(in crate::shell) struct OverviewDrag {
    pub(in crate::shell) view: ViewId,
    output_name: String,
    workspace: crate::desktop::WorkspaceId,
    anchor: Point<f64, Logical>,
    pointer: Point<f64, Logical>,
    pub(in crate::shell) tiles: OverviewPresentation,
    pub(in crate::shell) edge: edge::EdgeScroll,
}

impl ShellState {
    pub(crate) fn update_overview_pointer(&mut self, point: Option<Point<f64, Logical>>) {
        self.overview_pointer = point;
        if let (Some(drag), Some(point)) = (&mut self.overview_drag, point) {
            drag.pointer = point;
        }
        self.observe_overview_edge();
        self.observe_overview_scroll_context(point);
    }

    pub(crate) fn overview_tile_at(&self, point: Point<f64, Logical>) -> Option<OverviewTile> {
        self.presented_overview()?.into_iter().find(|tile| {
            self.desktop
                .overview_output_bounds(&tile.output_name)
                .is_some_and(|bounds| {
                    tile.projection.tile_logical(bounds).contains(point)
                        && tile
                            .projection
                            .viewport
                            .is_none_or(|clip| clip.to_f64().contains(point))
                })
        })
    }

    pub(crate) fn begin_overview_move(
        &mut self,
        id: ViewId,
        anchor: Point<f64, Logical>,
    ) -> Option<(WindowGrabStart, WlSurface)> {
        if !self.overview_open() || self.overview_drag.is_some() {
            return None;
        }
        let tiles = self.presented_overview()?;
        let grid = self.overview_grid();
        let tile = tiles
            .iter()
            .find(|tile| tile.views.contains(&id))
            .cloned()?;
        let root = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        let origin = self.presented_target(id)?.0.location;
        let start = self.begin_window_grab(&root, GrabKind::Move, WindowGrabSource::Overview)?;
        self.overview_drag = Some(OverviewDrag {
            view: id,
            output_name: tile.output_name,
            workspace: tile.workspace,
            anchor: anchor - Point::from(origin).to_f64(),
            pointer: self
                .overview_pointer
                .unwrap_or_else(|| tile.projection.forward(anchor)),
            tiles: grid,
            edge: Default::default(),
        });
        self.desktop.mark_move_overlay_moved(id);
        Some((start, root))
    }

    pub(crate) fn overview_move_point(&mut self, point: Point<f64, Logical>) -> Option<MovePoint> {
        self.update_overview_pointer(Some(point));
        let tile = self.overview_tile_at(point)?;
        let logical = tile.projection.inverse_visible(point)?;
        let mapped = self.desktop.projected_move_point(
            &tile.output_name,
            tile.workspace,
            (logical.x, logical.y),
        )?;
        let drag = self.overview_drag.as_mut()?;
        drag.output_name = tile.output_name;
        drag.workspace = tile.workspace;
        Some(mapped)
    }

    pub(crate) fn clear_overview_insert_hint(&mut self) {
        self.clear_insert_hint();
    }

    /// transfers pointer-owned membership into the general held sample before releasing it
    pub(crate) fn end_overview_move(&mut self) {
        if let Some(drag) = self.overview_drag.take() {
            self.retain_overview_drag_sample(drag.view, &drag.output_name, drag.workspace);
            self.resume_overview_camera_after_move();
        }
    }

    pub(in crate::shell) fn project_overview_drag(&self, tiles: &mut OverviewPresentation) {
        let Some(drag) = &self.overview_drag else {
            return;
        };
        crate::shell::overview::move_view_to_tile(
            tiles,
            drag.view,
            &drag.output_name,
            drag.workspace,
        );
    }
}

impl ShellState {
    pub(in crate::shell) fn overview_ghost_projection(
        &self,
        id: ViewId,
    ) -> Option<crate::desktop::overview::TileProjection> {
        if self.overview_drag.is_none() {
            return self.retained_overview_ghost_projection(id);
        }
        if !self.overview_scrolling() {
            return None;
        }
        let drag = self.overview_drag.as_ref().filter(|drag| drag.view == id)?;
        let point = drag.pointer;
        let tiles = self.presented_overview()?;
        let mut projection = tiles
            .iter()
            .find(|tile| tile.output_name == drag.output_name && tile.workspace == drag.workspace)?
            .projection;
        let bounds = self.desktop.overview_output_bounds(&drag.output_name)?;
        let clip = projection.viewport?;
        projection.source = self.desktop.target(id)?;
        projection.origin = point - drag.anchor.upscale(projection.scale);
        projection.tile = smithay::utils::Rectangle::new(
            (clip.loc - Point::from(bounds.location))
                .to_f64()
                .to_physical_precise_round(projection.output_scale),
            clip.size
                .to_f64()
                .to_physical_precise_round(projection.output_scale),
        );
        Some(projection)
    }
}

impl ShellState {
    pub(crate) fn refresh_overview_drop_target(&mut self, grab: &WindowGrabStart) -> bool {
        if !self.overview_scrolling() || self.overview_drag.is_none() {
            return false;
        }
        let point = self
            .overview_pointer
            .and_then(|point| self.overview_move_point(point));
        if let (WindowGrabStart::Tiled(grab), Some(point)) = (grab, point) {
            return self.refresh_insert_hint(grab, point);
        } else if point.is_none() {
            return self.clear_insert_hint();
        }
        false
    }
}
