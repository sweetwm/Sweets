use std::cmp::Reverse;

use smithay::{
    desktop::{
        LayerSurface, PopupKind, PopupManager, WindowSurfaceType, find_popup_root_surface,
        get_popup_toplevel_coords, utils::under_from_surface_tree,
    },
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::get_parent,
        shell::{wlr_layer::Layer, xdg::PopupSurface},
    },
};

use super::{
    LayerRecord, LayerScene, LayerScenePart, arrange::layer_map, lifecycle::surface_is_mapped,
};
use crate::{
    capture::ScenePurpose,
    layout::LayoutRect,
    shell::{
        PointerTarget, PopupConstraint, SceneBlur, SceneBlurAlphaMask, SceneBlurAlphaSource,
        SceneElement, SceneProtocolBlur, SceneSurface, SceneViewImage,
        appearance::effect::{backdrop_blur_alpha, popup_blur_element},
        popup::effective_geometry,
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
        let map = layer_map(output);
        let geometry = map.layer_geometry(&record.surface)?;
        Some((
            Rectangle::new(
                layer_root_location(output, &record.surface, geometry),
                geometry.size,
            ),
            output.name(),
        ))
    }

    /// every mapped layer root the scene places, front to back within `layers`
    fn placed_roots(&self, layers: &[Layer]) -> Vec<PlacedLayerRoot<'_>> {
        let mut placed = Vec::new();
        for layer in layers {
            for output in self.active_outputs() {
                let map = layer_map(&output);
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
                    placed.push(PlacedLayerRoot {
                        record,
                        layer: *layer,
                        root_location: layer_root_location(&output, surface, geometry),
                        output_bounds: output_bounds(&output),
                        output: output.clone(),
                    });
                }
            }
        }
        placed
    }

    pub(crate) fn scene_surfaces(
        &self,
        layers: &[Layer],
        global_blur: Option<SceneProtocolBlur>,
        part: LayerScenePart,
    ) -> Vec<SceneSurface> {
        let mut surfaces = Vec::new();
        for placed in self.placed_roots(layers) {
            let PlacedLayerRoot {
                record,
                layer,
                root_location,
                output_bounds,
                output,
            } = placed;
            let surface = &record.surface;
            let close_image = self.close_image(record);
            if part.includes_popups() {
                surfaces.extend(layer_popup_surfaces(
                    record,
                    root_location,
                    output_bounds,
                    &output.name(),
                    global_blur,
                    close_image,
                ));
            }
            if !part.includes_roots() {
                continue;
            }
            let protocol_blur = layer_protocol_blur(record, global_blur);
            let consumes_blur = (protocol_blur.is_some()
                && crate::protocol::surface_tree_has_blur(surface.wl_surface()))
                || layer_forced_blur_enabled(record, global_blur);
            surfaces.push(SceneSurface {
                snapshot_opacity: None,
                surface: surface.wl_surface().clone(),
                location: root_location,
                clip: Some(output_bounds),
                visibility: None,
                output_name: output.name(),
                image: close_image,
                damage_policy: Default::default(),
                rounding: None,
                border_ring: None,
                opacity: record.appearance.opacity().value(),
                protocol_blur,
                optimized_blur_source: matches!(layer, Layer::Background | Layer::Bottom)
                    && !consumes_blur,
                exclusive_output: false,
                special: false,
            });
        }
        surfaces
    }

    pub(crate) fn scene_elements(
        &mut self,
        layers: &[Layer],
        global_blur: Option<SceneProtocolBlur>,
        shadow: sweets_config::ShadowConfig,
        purpose: ScenePurpose,
        part: LayerScenePart,
    ) -> Vec<SceneElement> {
        let surfaces = self.scene_surfaces(layers, global_blur, part);
        let mut elements = Vec::with_capacity(surfaces.len());
        let mut animating = Vec::new();
        for mut surface in surfaces {
            let Some(index) = self.record_index_for_surface(&surface.surface) else {
                continue;
            };
            let record = &self.records[index];
            let root_index = (record.surface.wl_surface() == &surface.surface).then_some(index);
            let popup_index = root_index
                .is_none()
                .then_some(index)
                .filter(|_| xdg_popup_matches(record, &surface.surface));
            let layer = record.layer;
            let map_order = record.map_order;
            let mut push = |element| elements.push((layer, map_order, element));
            if let Some(style) = purpose.block_out(record.appearance.block_out()) {
                if style == sweets_config::BlockOutStyle::Black
                    && root_index.is_some()
                    && let Some(outer) = Self::outer_of(record.geometry)
                    && let Some(output) = record.resolved_output.as_ref()
                {
                    push(SceneElement::Border(
                        crate::shell::appearance::visual::block_out_fill(
                            record.block_out_id.clone(),
                            Default::default(),
                            Rectangle::new(outer.location.into(), outer.size.into()),
                            &output.name(),
                            false,
                            false,
                        ),
                    ));
                }
                continue;
            }
            // root and its popups share the owning layer's visual sample
            let sample = root_index
                .or(popup_index)
                .and_then(|index| self.open_sample(index));
            if let Some(sample) = sample {
                let offset = Point::from(sample.offset);
                surface.location += offset;
                surface.visibility = surface.visibility.map(|mut geometry| {
                    geometry.loc += offset;
                    geometry
                });
                surface.opacity *= sample.alpha;
                if let Some(blur) = &mut surface.protocol_blur {
                    blur.alpha *= sample.alpha;
                }
                if let Some(index) = root_index {
                    animating.push(index);
                }
            }
            let popup_surface = surface.surface.clone();
            let popup_geometry = surface.visibility;
            let output_name = surface.output_name.clone();
            push(SceneElement::Surface(surface));
            if let Some(index) = root_index {
                if let Some(mut blur) = layer_blur_element(&mut self.records[index], global_blur) {
                    if let Some(sample) = sample {
                        blur.geometry.loc += Point::from(sample.offset);
                        if let Some(SceneBlurAlphaMask {
                            source: SceneBlurAlphaSource::Live { location, .. },
                            ..
                        }) = blur.alpha_mask.as_mut()
                        {
                            *location += Point::from(sample.offset);
                        }
                    }
                    if let Some(sample) = sample {
                        blur.alpha *= sample.alpha;
                    }
                    self.records[index].presented_blur = Some(blur.clone());
                    push(SceneElement::Blur(blur));
                }
                // below the surface and below its backdrop, so nothing a root
                // casts is drawn over the root casting it
                if let Some(mut cast) = layer_shadow_element(&mut self.records[index], shadow) {
                    if let Some(sample) = sample {
                        let offset = Point::from(sample.offset);
                        cast.geometry.loc += offset;
                        cast.shape.loc += offset;
                        cast.content.loc += offset;
                        cast.fill = cast.fill.scaled(sample.alpha);
                    }
                    self.records[index].presented_shadow = Some(cast.clone());
                    push(SceneElement::Border(cast));
                }
                self.records[index].presented_dim = None;
                if let Some(SceneElement::DimAround(dim)) = layer_dim_around(&self.records[index])
                    .and_then(|request| request.at(sample.map_or(1.0, |sample| sample.visibility)))
                {
                    self.records[index].presented_dim = Some(dim.clone());
                    push(SceneElement::DimAround(dim));
                }
            } else if let Some(index) = popup_index {
                let record = &self.records[index];
                let forced = layer_popup_forced_blur_enabled(record, &popup_surface, global_blur);
                let blur = popup_geometry.and_then(|geometry| {
                    popup_blur_element(
                        &popup_surface,
                        forced
                            .then(|| layer_popup_protocol_blur(record, global_blur))
                            .flatten(),
                        geometry,
                        &output_name,
                        false,
                    )
                });
                if let Some(mut blur) = blur {
                    blur.snapshot_owner = self.close_image(record).refreshed();
                    blur.exclusive_output = true;
                    // Popup geometry already includes the sampled movement.
                    if let Some(sample) = sample {
                        blur.alpha *= sample.alpha;
                    }
                    push(SceneElement::Blur(blur));
                }
            }
        }
        animating.sort_unstable();
        animating.dedup();
        elements.extend(animating.into_iter().filter_map(|index| {
            let record = &self.records[index];
            self.open_damage(index)
                .map(|damage| (record.layer, record.map_order, SceneElement::Damage(damage)))
        }));
        if part.includes_roots() {
            elements.extend(self.close_scene_elements_for(layers, purpose));
        }
        // each selected part keeps its owner's map order and effect order
        elements.sort_by_key(|(layer, order, _)| {
            (
                layers.iter().position(|candidate| candidate == layer),
                Reverse(*order),
            )
        });
        elements
            .into_iter()
            .map(|(_, _, element)| element)
            .collect()
    }

    /// the layer surface under `point`, if any of `layers` holds one there
    pub(crate) fn surface_under(
        &self,
        point: Point<f64, Logical>,
        layers: &[Layer],
        part: LayerScenePart,
    ) -> Option<PointerTarget> {
        self.placed_roots(layers).into_iter().find_map(|placed| {
            if !placed.output_bounds.to_f64().contains(point) {
                return None;
            }
            let root = placed.record.surface.wl_surface();
            let popups = if part.includes_popups() {
                layer_popup_placements(placed.record, placed.root_location)
            } else {
                Vec::new()
            };
            let hit = popups
                .into_iter()
                .chain(
                    part.includes_roots()
                        .then(|| (root.clone(), placed.root_location)),
                )
                .find_map(|(surface, location)| {
                    under_from_surface_tree(&surface, point, location, WindowSurfaceType::ALL)
                });
            hit.map(|(surface, location)| PointerTarget {
                surface: Some(surface),
                location: location.to_f64(),
                focus_surface: root.clone(),
                resize_edge: None,
                tab: None,
            })
        })
    }

    /// the global logical rectangle one record's root is drawn at
    pub(in crate::shell::layer) fn record_outer(&self, index: usize) -> Option<LayoutRect> {
        Self::outer_of(self.records[index].geometry)
    }

    pub(in crate::shell::layer) fn outer_of(
        geometry: Option<Rectangle<i32, Logical>>,
    ) -> Option<LayoutRect> {
        let geometry = geometry?;
        Some(LayoutRect::new(
            (geometry.loc.x, geometry.loc.y),
            (geometry.size.w, geometry.size.h),
        ))
    }

    pub(crate) fn has_capture_block_out(&self, purpose: ScenePurpose) -> bool {
        self.records
            .iter()
            .any(|record| record.mapped && purpose.blocks(record.appearance.block_out_from()))
            || self.closing_blocks(purpose)
    }

    pub(crate) fn capture_blocks_surface(
        &self,
        surface: &WlSurface,
        purpose: ScenePurpose,
    ) -> bool {
        self.record_index_for_surface(surface)
            .is_some_and(|index| purpose.blocks(self.records[index].appearance.block_out_from()))
    }

    pub(crate) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.record_index_for_surface(surface)
            .is_some_and(|index| self.records[index].mapped)
    }

    /// whether the scene draws a layer surface whose tree contains `surface`
    pub(crate) fn scene_contains_surface(
        &self,
        surface: &WlSurface,
        fullscreen_outputs: &[&str],
    ) -> bool {
        let root = root_surface(surface);
        self.records.iter().any(|record| {
            record.mapped
                && record.in_map
                && record_owns_scene_root(record, &root)
                && record.resolved_output.as_ref().is_some_and(|output| {
                    record.layer == Layer::Overlay
                        || !fullscreen_outputs.contains(&output.name().as_str())
                })
        })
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
    let map = layer_map(output);
    let geometry = map.layer_geometry(&record.surface)?;
    let root_location = layer_root_location(output, &record.surface, geometry);
    let parent_location = root_location + get_popup_toplevel_coords(&popup);
    let bounds = output_bounds(output);
    Some(PopupConstraint {
        bounds: LayoutRect::new((bounds.loc.x, bounds.loc.y), (bounds.size.w, bounds.size.h)),
        parent_location,
    })
}

/// one mapped layer root the scene places, before any decoration
struct PlacedLayerRoot<'a> {
    record: &'a LayerRecord,
    layer: Layer,
    root_location: Point<i32, Logical>,
    output_bounds: Rectangle<i32, Logical>,
    output: Output,
}

/// the popups `layer_popup_surfaces` places, as surface and location alone
fn layer_popup_placements(
    record: &LayerRecord,
    root_location: Point<i32, Logical>,
) -> Vec<(WlSurface, Point<i32, Logical>)> {
    PopupManager::popups_for_surface(record.surface.wl_surface())
        .filter(|(popup, _)| surface_is_mapped(popup.wl_surface()))
        .map(|(popup, offset)| {
            (
                popup.wl_surface().clone(),
                root_location + offset - effective_geometry(&popup).loc,
            )
        })
        .collect()
}

fn layer_popup_surfaces(
    record: &LayerRecord,
    root_location: Point<i32, Logical>,
    clip: Rectangle<i32, Logical>,
    output_name: &str,
    global_blur: Option<SceneProtocolBlur>,
    image: SceneViewImage,
) -> Vec<SceneSurface> {
    PopupManager::popups_for_surface(record.surface.wl_surface())
        .filter(|(popup, _)| surface_is_mapped(popup.wl_surface()))
        .map(|(popup, offset)| {
            let popup_geometry = effective_geometry(&popup);
            let geometry = Rectangle::new(root_location + offset, popup_geometry.size);
            let (opacity, protocol_blur) = match &popup {
                PopupKind::Xdg(_) => (
                    record.appearance.popups().opacity().value(),
                    layer_popup_protocol_blur(record, global_blur),
                ),
                _ => (1.0, global_blur),
            };
            SceneSurface {
                snapshot_opacity: None,
                surface: popup.wl_surface().clone(),
                location: root_location + offset - popup_geometry.loc,
                clip: Some(clip),
                visibility: Some(geometry),
                output_name: output_name.to_owned(),
                image: if matches!(popup, PopupKind::Xdg(_)) {
                    match image {
                        SceneViewImage::Refresh(owner) => SceneViewImage::Contribute(owner),
                        other => other,
                    }
                } else {
                    SceneViewImage::Unrelated
                },
                damage_policy: Default::default(),
                rounding: None,
                border_ring: None,
                opacity,
                protocol_blur,
                optimized_blur_source: false,
                exclusive_output: false,
                special: false,
            }
        })
        .collect()
}

/// whether `root` is a record's own root or one of the popups the scene draws
fn record_owns_scene_root(record: &LayerRecord, root: &WlSurface) -> bool {
    record.surface.wl_surface() == root
        || PopupManager::popups_for_surface(record.surface.wl_surface())
            .any(|(popup, _)| popup.wl_surface() == root && surface_is_mapped(popup.wl_surface()))
}

fn xdg_popup_matches(record: &LayerRecord, surface: &WlSurface) -> bool {
    PopupManager::popups_for_surface(record.surface.wl_surface())
        .any(|(popup, _)| matches!(popup, PopupKind::Xdg(_)) && popup.wl_surface() == surface)
}

fn layer_popup_protocol_blur(
    record: &LayerRecord,
    global_blur: Option<SceneProtocolBlur>,
) -> Option<SceneProtocolBlur> {
    if record.appearance.popups().blur() == Some(false) {
        return None;
    }
    global_blur.map(|mut blur| {
        blur.alpha = backdrop_blur_alpha(
            record.appearance.popups().opacity(),
            sweets_config::ViewOpacity::OPAQUE,
        );
        blur.radius = record
            .appearance
            .popups()
            .corner_radius()
            .unwrap_or_default();
        if let Some(mode) = record.appearance.popups().blur_mode() {
            blur.mode = mode;
        }
        blur.visual_epoch = blur
            .visual_epoch
            .wrapping_add(record.appearance_epoch.rotate_left(32));
        blur
    })
}

fn layer_popup_forced_blur_enabled(
    record: &LayerRecord,
    surface: &WlSurface,
    global_blur: Option<SceneProtocolBlur>,
) -> bool {
    global_blur.is_some()
        && record.appearance.popups().blur() == Some(true)
        && !crate::protocol::surface_tree_has_blur(surface)
}

fn layer_protocol_blur(
    record: &LayerRecord,
    global_blur: Option<SceneProtocolBlur>,
) -> Option<SceneProtocolBlur> {
    if record.appearance.blur() == Some(false) {
        return None;
    }
    global_blur.map(|mut blur| {
        blur.alpha = backdrop_blur_alpha(
            record.appearance.opacity(),
            sweets_config::ViewOpacity::OPAQUE,
        );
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
    // the assumed radius shapes what the compositor itself draws behind this
    // surface, so a rounded shadow is not left standing around a square blur
    let radius = record.appearance.corner_radius().unwrap_or_default();
    let parameters = super::LayerBlurParameters {
        mode: blur.mode,
        strength: blur.strength,
        finish: blur.finish,
        radius,
        opacity: record.appearance.opacity(),
        blur_ignore_alpha: record.appearance.blur_ignore_alpha(),
    };
    if record.blur_parameters != Some(parameters) {
        record.blur_parameters = Some(parameters);
        record.blur_commit.increment();
    }
    let alpha_mask = parameters.blur_ignore_alpha.and_then(|threshold| {
        let arranged = layer_map(output).layer_geometry(&record.surface)?;
        Some(SceneBlurAlphaMask {
            image: crate::shell::ImageId::Layer(record.id()),
            source: SceneBlurAlphaSource::Live {
                surface: record.surface.wl_surface().clone(),
                location: layer_root_location(output, &record.surface, arranged),
            },
            threshold,
        })
    });
    Some(SceneBlur {
        snapshot_alpha: None,
        snapshot_owner: None,
        id: record.blur_id.clone(),
        commit: record.blur_commit,
        geometry,
        radius,
        regions: None,
        clip: None,
        mode: parameters.mode,
        strength: parameters.strength,
        finish: parameters.finish,
        alpha: backdrop_blur_alpha(parameters.opacity, sweets_config::ViewOpacity::OPAQUE),
        alpha_mask,
        output_name: output.name(),
        exclusive_output: true,
        special: false,
    })
}

/// the falloff cast behind one layer root, absent unless a rule asked for one
fn layer_shadow_element(
    record: &mut LayerRecord,
    shadow: sweets_config::ShadowConfig,
) -> Option<crate::shell::SceneBorder> {
    let enabled = !shadow.draws_nothing() && record.appearance.shadow() == Some(true);
    if !enabled {
        if record.shadow_parameters.take().is_some() {
            record.shadow_commit.increment();
        }
        return None;
    }
    let geometry = record.geometry?;
    let output = record.resolved_output.as_ref()?;
    let outer = crate::layout::LayoutRect::new(
        (geometry.loc.x, geometry.loc.y),
        (geometry.size.w, geometry.size.h),
    );
    let radius = record.appearance.corner_radius().unwrap_or_default();
    // a layer root has no border, so its outer and content rectangles are the
    // same and the assumed radius needs no expansion
    let resolved = crate::shell::appearance::shadow::geometry(outer, outer, radius, shadow);
    let fill = crate::shell::BorderFill::from_config(shadow.paint_for(false)).on_monitor(|| {
        let bounds = output_bounds(output);
        Some(LayoutRect::new(bounds.loc.into(), bounds.size.into()))
    });
    let parameters = super::LayerShadowParameters {
        radius: resolved.radius,
        hole_radius: resolved.hole_radius,
        reach: resolved.reach,
        power: shadow.power().value(),
        fill,
    };
    if record.shadow_parameters != Some(parameters) {
        // like a reshaped ring, a reshaped shadow needs a new element
        if record
            .shadow_parameters
            .is_some_and(|last| super::LayerShadowParameters { fill, ..last } != parameters)
        {
            record.shadow_id = smithay::backend::renderer::element::Id::new();
        }
        record.shadow_parameters = Some(parameters);
        record.shadow_commit.increment();
    }
    Some(crate::shell::appearance::visual::shadow_fill(
        record.shadow_id.clone(),
        record.shadow_commit,
        resolved,
        parameters.power,
        fill,
        &output.name(),
        false,
    ))
}

fn layer_root_location(
    output: &Output,
    layer: &LayerSurface,
    geometry: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    output.current_location() + geometry.loc - layer.geometry().loc
}

/// the dimmer one layer root draws behind it, absent unless a rule names one
pub(super) fn layer_dim_around(record: &LayerRecord) -> Option<crate::shell::DimAroundRequest> {
    let dim = record.appearance.dim_around();
    dim.color()?;
    let output = record.resolved_output.as_ref()?;
    let bounds = output_bounds(output);
    crate::shell::DimAroundRequest::new(
        dim,
        &output.name(),
        LayoutRect::new((bounds.loc.x, bounds.loc.y), (bounds.size.w, bounds.size.h)),
        false,
    )
}

pub(super) fn output_bounds(output: &Output) -> Rectangle<i32, Logical> {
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

pub(in crate::shell) fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}
