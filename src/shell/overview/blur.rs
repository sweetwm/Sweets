use std::sync::Arc;

use smithay::utils::{Logical, Rectangle};

use crate::{
    desktop::overview::{OverviewTile, TileProjection},
    layout::LayoutRect,
    shell::SceneBlur,
};

pub(super) fn project(
    mut effect: SceneBlur,
    tile: &OverviewTile,
    strength: f32,
) -> Option<SceneBlur> {
    if effect.exclusive_output {
        effect = confined(effect, tile)?;
    } else {
        effect.geometry = project_rect(effect.geometry, tile.projection);
        effect.radius = project_radius(effect.radius, tile.projection.scale);
        if let Some(regions) = effect.regions.as_deref() {
            effect.regions = Some(Arc::new(
                regions
                    .iter()
                    .map(|rect| project_rect(*rect, tile.projection))
                    .collect(),
            ));
        }
        if let Some(clip) = &mut effect.clip {
            clip.geometry = project_rect(clip.geometry, tile.projection);
            clip.radius = project_radius(clip.radius, tile.projection.scale);
        }
    }
    effect.alpha *= strength;
    Some(effect)
}

fn project_rect(
    rect: Rectangle<i32, Logical>,
    projection: TileProjection,
) -> Rectangle<i32, Logical> {
    let first = projection.forward(rect.loc.to_f64()).to_i32_round();
    let last = projection
        .forward((rect.loc + rect.size.to_point()).to_f64())
        .to_i32_round();
    Rectangle::new(first, (last - first).to_size())
}

fn project_radius(radius: sweets_config::CornerRadius, scale: f64) -> sweets_config::CornerRadius {
    sweets_config::CornerRadius::from_corners(
        radius
            .corners()
            .map(|value| (f64::from(value) * scale).round() as u16),
    )
}

fn confined(effect: SceneBlur, tile: &OverviewTile) -> Option<SceneBlur> {
    let projection = tile.projection;
    let origin = projection.origin.to_i32_round();
    let end = (projection.origin
        + smithay::utils::Point::from(projection.source.size)
            .to_f64()
            .upscale(projection.scale))
    .to_i32_round();
    let current = LayoutRect::new(origin.into(), (end - origin).to_size().into());
    let radius = project_radius(effect.radius, projection.scale);
    let clip_radius = effect
        .clip
        .map(|clip| project_radius(clip.radius, projection.scale));
    let mut effect = effect.projected_resize(projection.source, current, radius)?;
    if let Some(clip) = &mut effect.clip {
        if let Some(radius) = clip_radius {
            clip.radius = radius;
        }
    }
    effect.output_name.clone_from(&tile.output_name);
    effect.exclusive_output = true;
    Some(effect)
}
