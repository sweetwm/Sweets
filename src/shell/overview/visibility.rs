use std::{cell::OnceCell, collections::HashSet};

use smithay::utils::Rectangle;

use crate::{
    desktop::{ViewId, overview::TileProjection},
    layout::LayoutRect,
    shell::{SceneSurface, ShellState},
};

use super::{OverviewPresentation, projection::expand_drag_source, spill};

pub(super) fn drag_surface_fragments(
    surface: &SceneSurface,
    projection: TileProjection,
    outputs: &[(&str, LayoutRect, f64)],
) -> Vec<SceneSurface> {
    let Some(bounds) = spill::surface_bounds(surface) else {
        return Vec::new();
    };
    let visible = expand_drag_source(projection, bounds).visibility(bounds);
    outputs
        .iter()
        .filter_map(|(name, output, _)| {
            let clip = Rectangle::new(output.location.into(), output.size.into());
            let mut fragment = surface.clone();
            fragment.clip = None;
            fragment.visibility = Some(visible.intersection(clip)?);
            fragment.output_name = (*name).to_owned();
            fragment.exclusive_output = true;
            Some(fragment)
        })
        .collect()
}

impl ShellState {
    pub(in crate::shell) fn project_scene_surfaces(
        &self,
        overview: Option<&OverviewPresentation>,
        id: ViewId,
        scene: &mut Vec<SceneSurface>,
    ) {
        let Some(tile) =
            overview.and_then(|tiles| tiles.iter().find(|tile| tile.views.contains(&id)))
        else {
            return;
        };
        let outputs = self.overview_outputs();
        if let Some(projection) = self.overview_ghost_projection(id) {
            *scene = scene
                .iter()
                .flat_map(|surface| drag_surface_fragments(surface, projection, &outputs))
                .collect();
            return;
        }
        let strength = self.overview_effect_strength(&tile.output_name, tile.workspace, false);
        let mut extra: Vec<SceneSurface> = Vec::new();
        for surface in scene.iter_mut() {
            let bounds = spill::surface_bounds(surface);
            // `bounds` already holds the clip, which is in workspace coordinates
            surface.clip = None;
            let pieces = if strength > 0.0 && surface.opacity > 0.0 && !surface.exclusive_output {
                bounds.map_or_else(Vec::new, |bounds| spill::pieces(tile, bounds, &outputs))
            } else {
                Vec::new()
            };
            let mut visibility = bounds
                .map(|bounds| tile.projection.visibility(bounds))
                .unwrap_or_default();
            let mut recipients: Vec<SceneSurface> = Vec::new();
            for piece in pieces {
                if piece.output_name == tile.output_name {
                    visibility = if visibility.size.w > 0 && visibility.size.h > 0 {
                        visibility.merge(piece.visibility)
                    } else {
                        piece.visibility
                    };
                } else if let Some(recipient) = recipients
                    .iter_mut()
                    .find(|recipient| recipient.output_name == piece.output_name)
                {
                    recipient.visibility = recipient
                        .visibility
                        .map(|bounds| bounds.merge(piece.visibility));
                } else {
                    let mut recipient = surface.clone();
                    recipient.output_name = piece.output_name;
                    recipient.visibility = Some(piece.visibility);
                    recipient.exclusive_output = true;
                    recipients.push(recipient);
                }
            }
            surface.visibility = Some(visibility);
            surface.output_name.clone_from(&tile.output_name);
            surface.exclusive_output = true;
            extra.extend(recipients);
        }
        scene.extend(extra);
    }
}

impl ShellState {
    pub(in crate::shell) fn view_is_drawn(&self, id: ViewId, target: bool) -> bool {
        self.view_is_drawn_when(id, target, &OnceCell::new(), || self.desktop.is_visible(id))
    }

    /// `view_is_drawn` for a caller that already knows part of `visible`.
    /// `drawn` holds `views_in_scene`, so a pass over every view builds one scene.
    pub(in crate::shell) fn view_is_drawn_when(
        &self,
        id: ViewId,
        target: bool,
        drawn: &OnceCell<HashSet<ViewId>>,
        visible: impl Fn() -> bool,
    ) -> bool {
        let projected =
            self.overview_scrolling() || (!target && self.presented_overview_has_viewport());
        if !projected {
            return visible();
        }
        if !target {
            return drawn.get_or_init(|| self.views_in_scene()).contains(&id);
        }
        let tiles = self.current_overview_presentation();
        let Some(tiles) = tiles else {
            return visible();
        };
        let Some(tile) = tiles.iter().find(|tile| tile.views.contains(&id)) else {
            return false;
        };
        let projection = self
            .overview_drag
            .as_ref()
            .and_then(|_| self.overview_ghost_projection(id))
            .unwrap_or(tile.projection);
        visible()
            && self.desktop.target(id).is_some_and(|bounds| {
                let bounds =
                    smithay::utils::Rectangle::new(bounds.location.into(), bounds.size.into());
                let visible = projection.visibility(bounds);
                if visible.size.w > 0 && visible.size.h > 0 {
                    return true;
                }
                let Some(source) = self.presented_overview().and_then(|tiles| {
                    tiles.into_iter().find(|source| {
                        source.output_name == tile.output_name && source.workspace == tile.workspace
                    })
                }) else {
                    return false;
                };
                crosses_viewport(source.projection, projection, bounds)
            })
    }

    /// views the scene shows through their window, a popup or an X11 menu
    fn views_in_scene(&self) -> HashSet<ViewId> {
        self.scene_surfaces()
            .iter()
            .filter(|surface| surface.has_visible_area())
            .flat_map(|surface| {
                let surface = &surface.surface;
                let window = self
                    .views
                    .iter()
                    .find(|view| view.root_surface() == surface)
                    .map(|view| view.id());
                [
                    window,
                    self.popup_root_view(surface),
                    self.unmanaged_x11_owner(surface),
                ]
            })
            .flatten()
            .collect()
    }
}

fn crosses_viewport(
    mut start: crate::desktop::overview::TileProjection,
    mut end: crate::desktop::overview::TileProjection,
    bounds: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
) -> bool {
    let clip = match (start.viewport, end.viewport) {
        (Some(a), Some(b)) => a.merge(b),
        _ => return false,
    };
    start.viewport = None;
    end.viewport = None;
    start
        .visibility(bounds)
        .merge(end.visibility(bounds))
        .intersection(clip)
        .is_some_and(|visible| visible.size.w > 0 && visible.size.h > 0)
}
