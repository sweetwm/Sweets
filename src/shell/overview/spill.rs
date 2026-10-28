use smithay::{
    desktop::utils::bbox_from_surface_tree,
    utils::{Logical, Point, Rectangle},
};

use crate::{
    desktop::overview::{OverviewTile, TileProjection},
    layout::LayoutRect,
    shell::{SceneElement, SceneSurface, SceneViewImage},
};

use crate::shell::SceneProjectedRun;

pub(super) struct Spill {
    pub(super) output_name: String,
    pub(super) projection: TileProjection,
    pub(super) visibility: Rectangle<i32, Logical>,
}

pub(super) fn surface_bounds(surface: &SceneSurface) -> Option<Rectangle<i32, Logical>> {
    let bounds = surface
        .visibility
        .unwrap_or_else(|| bbox_from_surface_tree(&surface.surface, surface.location));
    surface
        .clip
        .map_or(Some(bounds), |clip| bounds.intersection(clip))
        .filter(|bounds| bounds.size.w > 0 && bounds.size.h > 0)
}

pub(super) fn pieces(
    tile: &OverviewTile,
    bounds: Rectangle<i32, Logical>,
    outputs: &[(&str, LayoutRect, f64)],
) -> Vec<Spill> {
    let source = Rectangle::<i32, Logical>::new(
        tile.projection.source.location.into(),
        tile.projection.source.size.into(),
    );
    if source.contains_rect(bounds) {
        return Vec::new();
    }
    let Some((_, owner, _)) = outputs
        .iter()
        .find(|(name, _, _)| *name == tile.output_name)
    else {
        return Vec::new();
    };
    let clip = tile.projection.tile_logical(*owner);
    let first = tile.projection.forward(bounds.loc.to_f64());
    let last = tile
        .projection
        .forward((bounds.loc + bounds.size.to_point()).to_f64());
    let source = source.merge(bounds);
    let mut result = Vec::new();
    for (name, output, scale) in outputs {
        let origin = Point::from(output.location).to_f64();
        let start = (clip.loc - origin).to_physical_precise_round(*scale);
        let end = (clip.loc + clip.size.to_point() - origin).to_physical_precise_round(*scale);
        let inside = Rectangle::new(start, (end - start).to_size());
        let viewport = Rectangle::from_size(
            Point::from(output.size)
                .to_physical_precise_round(*scale)
                .to_size(),
        );
        let start = (first - origin).to_physical_precise_round(*scale);
        let end = (last - origin).to_physical_precise_round(*scale);
        let visible = Rectangle::new(start, (end - start).to_size());
        for crop in viewport.subtract_rect(inside) {
            let Some(visible) = visible.intersection(crop) else {
                continue;
            };
            let mut projection = tile.projection;
            // preparation may extend past the source viewport without moving the camera
            projection.origin = projection.forward(source.loc.to_f64());
            projection.source = LayoutRect::new(source.loc.into(), source.size.into());
            projection.tile = crop;
            projection.output_scale = *scale;
            projection.viewport = None;
            let start = visible.loc.to_f64().to_logical(*scale) + origin;
            let end = (visible.loc + visible.size.to_point())
                .to_f64()
                .to_logical(*scale)
                + origin;
            let location = Point::from((start.x.floor() as i32, start.y.floor() as i32));
            result.push(Spill {
                output_name: (*name).to_owned(),
                projection,
                visibility: Rectangle::new(
                    location,
                    (Point::from((end.x.ceil() as i32, end.y.ceil() as i32)) - location).to_size(),
                ),
            });
        }
    }
    result
}

pub(super) fn elements(
    tile: &OverviewTile,
    element: &SceneElement,
    strength: f32,
    outputs: &[(&str, LayoutRect, f64)],
) -> Vec<SceneElement> {
    if strength <= 0.0 {
        return Vec::new();
    }
    let bounds = match element {
        SceneElement::Surface(surface) if !surface.exclusive_output && surface.opacity > 0.0 => {
            surface_bounds(surface)
        }
        SceneElement::Border(border) if !border.exclusive_output => {
            border.clip.map_or(Some(border.geometry), |clip| {
                border.geometry.intersection(clip)
            })
        }
        _ => None,
    };
    let Some(bounds) = bounds else {
        return Vec::new();
    };
    pieces(tile, bounds, outputs)
        .into_iter()
        .map(|spill| {
            let mut element = element.clone();
            match &mut element {
                SceneElement::Surface(surface) => {
                    surface.opacity *= strength;
                    surface.output_name.clone_from(&spill.output_name);
                    surface.image = surface
                        .image
                        .retained()
                        .map_or(SceneViewImage::Unrelated, SceneViewImage::Retain);
                }
                SceneElement::Border(border) => {
                    border.fill = border.fill.scaled(strength);
                    border.output_name.clone_from(&spill.output_name);
                    border.snapshot_owner = None;
                }
                _ => {}
            }
            SceneElement::Projected(Box::new(SceneProjectedRun {
                role: crate::shell::ProjectionRole::Workspace,
                output_name: spill.output_name,
                projection: spill.projection,
                elements: vec![element],
            }))
        })
        .collect()
}
