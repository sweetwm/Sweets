use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::{
    desktop::{GrabKind, MovePoint, ViewId, overview::OverviewTile},
    shell::{ShellState, WindowGrabSource, WindowGrabStart, overview::OverviewPresentation},
};

pub(in crate::shell) struct OverviewDrag {
    view: ViewId,
    output_name: String,
    workspace: crate::desktop::WorkspaceId,
}

impl ShellState {
    pub(crate) fn update_overview_pointer(&mut self, point: Option<Point<f64, Logical>>) {
        self.overview_pointer = point;
    }

    pub(crate) fn overview_tile_at(&self, point: Point<f64, Logical>) -> Option<OverviewTile> {
        self.presented_overview()?.into_iter().find(|tile| {
            self.desktop
                .overview_output_bounds(&tile.output_name)
                .is_some_and(|bounds| tile.projection.tile_logical(bounds).contains(point))
        })
    }

    pub(crate) fn begin_overview_move(
        &mut self,
        id: ViewId,
    ) -> Option<(WindowGrabStart, WlSurface)> {
        if !self.overview_open() || self.overview_drag.is_some() {
            return None;
        }
        let tile = self
            .presented_overview()?
            .into_iter()
            .find(|tile| tile.views.contains(&id))?;
        let root = self
            .views
            .iter()
            .find(|view| view.id() == id)?
            .root_surface()
            .clone();
        let start = self.begin_window_grab(&root, GrabKind::Move, WindowGrabSource::Overview)?;
        self.overview_drag = Some(OverviewDrag {
            view: id,
            output_name: tile.output_name,
            workspace: tile.workspace,
        });
        self.desktop.mark_move_overlay_moved(id);
        Some((start, root))
    }

    pub(crate) fn overview_move_point(&mut self, point: Point<f64, Logical>) -> Option<MovePoint> {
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
