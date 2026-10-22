use std::collections::HashMap;

use smithay::{
    backend::renderer::{element::Id, utils::CommitCounter},
    utils::{Logical, Rectangle},
};

use crate::{
    desktop::{DesktopState, WorkspaceId, overview::OverviewTile},
    shell::{BorderFill, SceneBorder, SceneElement, SceneFillKind},
};

#[derive(Default)]
pub(in crate::shell) struct OverviewVisuals {
    tiles: HashMap<(String, WorkspaceId), TileVisual>,
}

struct TileVisual {
    fill: Id,
    ring: Id,
    hover: Id,
    shadow: Id,
    commit: CommitCounter,
    last: (
        Rectangle<i32, Logical>,
        sweets_config::OverviewConfig,
        sweets_config::ShadowConfig,
        bool,
        bool,
        f32,
    ),
}

impl OverviewVisuals {
    pub(in crate::shell) fn elements(
        &mut self,
        tiles: &[OverviewTile],
        config: sweets_config::OverviewConfig,
        desktop: &DesktopState,
        shadow: sweets_config::ShadowConfig,
        progress: &[(String, f32)],
        pointer: Option<smithay::utils::Point<f64, Logical>>,
    ) -> Vec<SceneElement> {
        self.tiles.retain(|(output, workspace), _| {
            tiles
                .iter()
                .any(|tile| &tile.output_name == output && tile.workspace == *workspace)
        });
        let mut elements = Vec::new();
        let mut shadows = Vec::new();
        for tile in tiles {
            let Some(bounds) = desktop.overview_output_bounds(&tile.output_name) else {
                continue;
            };
            let logical = tile.projection.tile_logical(bounds);
            let geometry = Rectangle::new(logical.loc.to_i32_round(), logical.size.to_i32_round());
            let alpha = progress
                .iter()
                .find(|(name, _)| *name == tile.output_name)
                .map_or(1.0, |(_, alpha)| *alpha);
            let hovered = pointer.is_some_and(|point| {
                logical.contains(point)
                    && tile
                        .projection
                        .viewport
                        .is_none_or(|clip| clip.to_f64().contains(point))
            });
            let parameters = (geometry, config, shadow, tile.selected, hovered, alpha);
            let visual = self
                .tiles
                .entry((tile.output_name.clone(), tile.workspace))
                .or_insert_with(|| TileVisual {
                    fill: Id::new(),
                    ring: Id::new(),
                    hover: Id::new(),
                    shadow: Id::new(),
                    commit: CommitCounter::default(),
                    last: parameters,
                });
            if visual.last != parameters {
                visual.last = parameters;
                visual.commit.increment();
            }
            if tile.selected && config.selected_width() > 0 {
                let width = config.selected_width();
                let shape = Rectangle::new(
                    geometry.loc - smithay::utils::Point::from((width, width)),
                    (geometry.size.w + width * 2, geometry.size.h + width * 2).into(),
                );
                elements.push(SceneElement::Border(border(
                    visual.ring.clone(),
                    visual.commit,
                    SceneFillKind::Ring,
                    shape,
                    geometry,
                    width,
                    config.selected(),
                    config.corner_radius(),
                    &tile.output_name,
                    alpha,
                )));
            }
            if hovered && config.selected_width() > 0 {
                let width = config.selected_width();
                let content = Rectangle::new(
                    geometry.loc + smithay::utils::Point::from((width, width)),
                    (
                        (geometry.size.w - width * 2).max(1),
                        (geometry.size.h - width * 2).max(1),
                    )
                        .into(),
                );
                elements.push(SceneElement::Border(border(
                    visual.hover.clone(),
                    visual.commit,
                    SceneFillKind::Ring,
                    geometry,
                    content,
                    width,
                    config.selected(),
                    config.corner_radius(),
                    &tile.output_name,
                    alpha * 0.5,
                )));
            }
            let mut fill = border(
                visual.fill.clone(),
                visual.commit,
                SceneFillKind::Whole,
                geometry,
                geometry,
                0,
                config.tile_color(),
                config.corner_radius(),
                &tile.output_name,
                alpha,
            );
            if config.tile() == sweets_config::OverviewTile::Wallpaper {
                elements.push(SceneElement::Wallpaper(fill.clone()));
            } else {
                elements.push(SceneElement::Border(fill.clone()));
            }
            if config.shadow() && !shadow.with_enabled(true).draws_nothing() {
                let rect =
                    crate::layout::LayoutRect::new(geometry.loc.into(), geometry.size.into());
                fill = super::super::appearance::visual::shadow_fill(
                    visual.shadow.clone(),
                    visual.commit,
                    super::super::appearance::shadow::geometry(
                        rect,
                        rect,
                        sweets_config::CornerRadius::uniform(config.corner_radius() as u16),
                        shadow,
                    ),
                    shadow.power().value(),
                    BorderFill::from_config(shadow.paint_for(tile.selected)).scaled(alpha),
                    &tile.output_name,
                    false,
                );
                fill.exclusive_output = true;
                shadows.push(SceneElement::Border(fill));
            }
        }
        elements.extend(shadows);
        for element in &mut elements {
            let fill = match element {
                SceneElement::Border(fill) | SceneElement::Wallpaper(fill) => fill,
                _ => continue,
            };
            if let Some(clip) = tiles
                .iter()
                .find(|tile| tile.output_name == fill.output_name)
                .and_then(|tile| tile.projection.viewport)
            {
                if fill.kind == SceneFillKind::Ring {
                    fill.clip = Some(clip);
                } else {
                    fill.geometry = fill.geometry.intersection(clip).unwrap_or_default();
                }
            }
        }
        elements
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one fill carries its identity, shape, paint and output"
)]
fn border(
    id: Id,
    commit: CommitCounter,
    kind: SceneFillKind,
    geometry: Rectangle<i32, Logical>,
    content: Rectangle<i32, Logical>,
    width: i32,
    color: sweets_config::Rgba,
    radius: i32,
    output: &str,
    alpha: f32,
) -> SceneBorder {
    SceneBorder {
        id,
        commit,
        kind,
        fill: BorderFill::solid(super::super::appearance::border::premultiplied(color).into())
            .scaled(alpha),
        geometry,
        shape: geometry,
        content,
        content_radius: sweets_config::CornerRadius::uniform(radius as u16),
        width,
        primary: true,
        snapshot_owner: None,
        output_name: output.to_owned(),
        exclusive_output: true,
        special: false,
        clip: None,
    }
}
