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
    shell::{
        PointerTarget, PopupConstraint, SceneBlur, SceneBlurAlphaMask, SceneElement,
        SceneProtocolBlur, SceneSurface,
    },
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

    pub(crate) fn scene_surfaces(
        &self,
        layers: &[Layer],
        global_blur: Option<SceneProtocolBlur>,
    ) -> Vec<SceneSurface> {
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
                        global_blur,
                    ));
                    let protocol_blur = layer_protocol_blur(record, global_blur);
                    let consumes_blur = (protocol_blur.is_some()
                        && crate::protocol::surface_tree_has_blur(surface.wl_surface()))
                        || layer_forced_blur_enabled(record, global_blur);
                    surfaces.push(SceneSurface {
                        surface: surface.wl_surface().clone(),
                        location: root_location,
                        clip: Some(output_bounds),
                        visibility: None,
                        output_name: output.name(),
                        snapshot_owner: None,
                        damage_policy: Default::default(),
                        rounding: None,
                        opacity: record.appearance.opacity().value(),
                        protocol_blur,
                        optimized_blur_source: matches!(layer, Layer::Background | Layer::Bottom)
                            && !consumes_blur,
                        special: false,
                    });
                }
            }
        }
        surfaces
    }

    pub(crate) fn scene_elements(
        &mut self,
        layers: &[Layer],
        global_blur: Option<SceneProtocolBlur>,
    ) -> Vec<SceneElement> {
        let surfaces = self.scene_surfaces(layers, global_blur);
        let mut elements = Vec::with_capacity(surfaces.len());
        for surface in surfaces {
            let root_index = self.records.iter().position(|record| {
                record.mapped && record.surface.wl_surface() == &surface.surface
            });
            elements.push(SceneElement::Surface(surface));
            let Some(index) = root_index else {
                continue;
            };
            if let Some(blur) = layer_blur_element(&mut self.records[index], global_blur) {
                elements.push(SceneElement::Blur(blur));
            }
        }
        elements
    }

    pub(crate) fn surface_under(
        &self,
        point: Point<f64, Logical>,
        layers: &[Layer],
    ) -> Option<PointerTarget> {
        self.scene_surfaces(layers, None)
            .into_iter()
            .find_map(|scene| {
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
    global_blur: Option<SceneProtocolBlur>,
) -> Vec<SceneSurface> {
    PopupManager::popups_for_surface(record.surface.wl_surface())
        .filter(|(popup, _)| surface_is_mapped(popup.wl_surface()))
        .map(|(popup, offset)| {
            let opacity = if matches!(&popup, PopupKind::Xdg(_)) {
                record.appearance.popups().opacity().value()
            } else {
                1.0
            };
            SceneSurface {
                surface: popup.wl_surface().clone(),
                location: root_location + offset - popup.geometry().loc,
                clip: Some(clip),
                visibility: None,
                output_name: output_name.to_owned(),
                snapshot_owner: None,
                damage_policy: Default::default(),
                rounding: None,
                opacity,
                protocol_blur: global_blur,
                optimized_blur_source: false,
                special: false,
            }
        })
        .collect()
}

fn layer_protocol_blur(
    record: &LayerRecord,
    global_blur: Option<SceneProtocolBlur>,
) -> Option<SceneProtocolBlur> {
    if record.appearance.blur() == Some(false) {
        return None;
    }
    global_blur.map(|mut blur| {
        if let Some(mode) = record.appearance.blur_mode() {
            blur.mode = mode;
        }
        blur.visual_epoch = blur
            .visual_epoch
            .wrapping_add(record.appearance_epoch.rotate_left(32));
        blur
    })
}

fn layer_forced_blur_enabled(record: &LayerRecord, global_blur: Option<SceneProtocolBlur>) -> bool {
    global_blur.is_some()
        && record.appearance.blur() == Some(true)
        && !crate::protocol::surface_tree_has_blur(record.surface.wl_surface())
}

fn layer_blur_element(
    record: &mut LayerRecord,
    global_blur: Option<SceneProtocolBlur>,
) -> Option<SceneBlur> {
    let Some(mut blur) = global_blur.filter(|_| layer_forced_blur_enabled(record, global_blur))
    else {
        if record.blur_parameters.take().is_some() {
            record.blur_commit.increment();
        }
        return None;
    };
    let geometry = record.geometry?;
    let output = record.resolved_output.as_ref()?;
    if let Some(mode) = record.appearance.blur_mode() {
        blur.mode = mode;
    }
    let parameters = super::LayerBlurParameters {
        mode: blur.mode,
        strength: blur.strength,
        noise: blur.noise,
        opacity: record.appearance.opacity(),
        blur_ignore_alpha: record.appearance.blur_ignore_alpha(),
    };
    if record.blur_parameters != Some(parameters) {
        record.blur_parameters = Some(parameters);
        record.blur_commit.increment();
    }
    let alpha_mask = parameters.blur_ignore_alpha.and_then(|threshold| {
        let arranged = layer_map_for_output(output).layer_geometry(&record.surface)?;
        Some(SceneBlurAlphaMask {
            surface: record.surface.wl_surface().clone(),
            location: layer_root_location(output, &record.surface, arranged),
            threshold,
        })
    });
    Some(SceneBlur {
        id: record.blur_id.clone(),
        commit: record.blur_commit,
        geometry,
        radius: Default::default(),
        regions: None,
        clip: None,
        mode: parameters.mode,
        strength: parameters.strength,
        noise: parameters.noise,
        alpha: parameters.opacity.value(),
        alpha_mask,
        output_name: output.name(),
        special: false,
    })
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
