use smithay::{
    desktop::{
        LayerSurface, PopupKind, PopupManager, WindowSurfaceType, find_popup_root_surface,
        get_popup_toplevel_coords, layer_map_for_output, utils::under_from_surface_tree,
    },
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::get_parent,
        shell::{wlr_layer::Layer, xdg::PopupSurface},
    },
};

use super::{LayerRecord, LayerScene, lifecycle::surface_is_mapped};
use crate::{
    layout::LayoutRect,
    shell::{PointerTarget, PopupConstraint, SceneSurface},
};

impl LayerScene {
    pub(crate) fn input_method_parent_geometry(
        &self,
        surface: &WlSurface,
    ) -> Option<(Rectangle<i32, Logical>, String)> {
        let record = self
            .records
            .iter()
            .find(|record| record.mapped && record.surface.wl_surface() == surface)?;
        let output = record.resolved_output.as_ref()?;
        let map = layer_map_for_output(output);
        let geometry = map.layer_geometry(&record.surface)?;
        Some((
            Rectangle::new(
                layer_root_location(output, &record.surface, geometry),
                geometry.size,
            ),
            output.name(),
        ))
    }

    pub(crate) fn scene_surfaces(&self, layers: &[Layer]) -> Vec<SceneSurface> {
        let mut surfaces = Vec::new();
        for layer in layers {
            for output in self.active_outputs() {
                let map = layer_map_for_output(&output);
                for surface in map.layers_on(*layer).rev() {
                    let Some(record) = self
                        .records
                        .iter()
                        .find(|record| record.mapped && record.surface == *surface)
                    else {
                        continue;
                    };
                    let Some(geometry) = map.layer_geometry(surface) else {
                        continue;
                    };
                    let root_location = layer_root_location(&output, surface, geometry);
                    let output_bounds = output_bounds(&output);
                    surfaces.extend(layer_popup_surfaces(
                        record,
                        root_location,
                        output_bounds,
                        &output.name(),
                    ));
                    surfaces.push(SceneSurface {
                        surface: surface.wl_surface().clone(),
                        location: root_location,
                        clip: Some(output_bounds),
                        visibility: None,
                        output_name: output.name(),
                        snapshot_owner: None,
                        damage_policy: Default::default(),
                        rounding: None,
                        opacity: 1.0,
                        protocol_blur: None,
                        optimized_blur_source: matches!(layer, Layer::Background | Layer::Bottom),
                        special: false,
                    });
                }
            }
        }
        surfaces
    }

    pub(crate) fn surface_under(
        &self,
        point: Point<f64, Logical>,
        layers: &[Layer],
    ) -> Option<PointerTarget> {
        self.scene_surfaces(layers).into_iter().find_map(|scene| {
            if scene
                .clip
                .is_some_and(|clip| !clip.to_f64().contains(point))
            {
                return None;
            }
            let root = self.layer_root_for_surface(&scene.surface)?;
            under_from_surface_tree(
                &scene.surface,
                point,
                scene.location,
                WindowSurfaceType::ALL,
            )
            .map(|(surface, location)| PointerTarget {
                surface: Some(surface),
                location: location.to_f64(),
                focus_surface: root,
            })
        })
    }

    pub(crate) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.record_index_for_surface(surface)
            .is_some_and(|index| self.records[index].mapped)
    }
}

pub(super) fn popup_constraint(
    layers: &LayerScene,
    popup: &PopupSurface,
) -> Option<PopupConstraint> {
    let popup = PopupKind::Xdg(popup.clone());
    let root = find_popup_root_surface(&popup).ok()?;
    let record = layers
        .records
        .iter()
        .find(|record| record.mapped && record.surface.wl_surface() == &root)?;
    let output = record.resolved_output.as_ref()?;
    let map = layer_map_for_output(output);
    let geometry = map.layer_geometry(&record.surface)?;
    let root_location = layer_root_location(output, &record.surface, geometry);
    let parent_location = root_location + get_popup_toplevel_coords(&popup);
    let bounds = output_bounds(output);
    Some(PopupConstraint {
        bounds: LayoutRect::new((bounds.loc.x, bounds.loc.y), (bounds.size.w, bounds.size.h)),
        parent_location,
    })
}

fn layer_popup_surfaces(
    record: &LayerRecord,
    root_location: Point<i32, Logical>,
    clip: Rectangle<i32, Logical>,
    output_name: &str,
) -> Vec<SceneSurface> {
    PopupManager::popups_for_surface(record.surface.wl_surface())
        .filter(|(popup, _)| surface_is_mapped(popup.wl_surface()))
        .map(|(popup, offset)| SceneSurface {
            surface: popup.wl_surface().clone(),
            location: root_location + offset - popup.geometry().loc,
            clip: Some(clip),
            visibility: None,
            output_name: output_name.to_owned(),
            snapshot_owner: None,
            damage_policy: Default::default(),
            rounding: None,
            opacity: 1.0,
            protocol_blur: None,
            optimized_blur_source: false,
            special: false,
        })
        .collect()
}

fn layer_root_location(
    output: &Output,
    layer: &LayerSurface,
    geometry: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    output.current_location() + geometry.loc - layer.geometry().loc
}

fn output_bounds(output: &Output) -> Rectangle<i32, Logical> {
    let size = output
        .current_mode()
        .map(|mode| {
            output.current_transform().transform_size(
                mode.size
                    .to_f64()
                    .to_logical(output.current_scale().fractional_scale())
                    .to_i32_round(),
            )
        })
        .unwrap_or_default();
    Rectangle::new(output.current_location(), size)
}

pub(super) fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}
