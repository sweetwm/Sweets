use std::{cell::RefCell, rc::Rc};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Color32F,
            element::{
                Element, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                render_elements,
                solid::{SolidColorBuffer, SolidColorRenderElement},
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
                texture::TextureRenderElement,
                utils::{CropRenderElement, RescaleRenderElement},
            },
            gles::{GlesRenderer, GlesTexture},
        },
    },
    input::pointer::{CursorImageStatus, CursorImageSurfaceData},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Physical, Point, Rectangle, Size, Transform},
    wayland::compositor::with_states,
};

use crate::{
    animation::AnimationFamily, cursor::CursorThemeSnapshot, protocol::surface_client_scale,
    shell::SceneElement,
};

mod blur;
mod capture;
mod constant_alpha;
mod cursor_scale;
mod damage;
mod feedback;
#[cfg(test)]
mod framebuffer_effect_contract;
mod geometry;
mod optimized_source;
mod rounding;
mod snapshot;
mod surface_tree;

pub(crate) use blur::OptimizedBlurStats;
use blur::{AlphaMaskCache, BlurRenderElement, OptimizedBlurCache};
pub(crate) use capture::{
    CaptureRenderContext, CaptureRenderError, capture_display_frame, finish_capture_readback,
    render_capture,
};
pub(crate) use constant_alpha::surface_tree_constant_alpha_is_opaque;
use cursor_scale::{ScaledXwaylandCursor, scale_for_buffer, scale_shader};
use damage::{FullCommitDamage, requires_full_commit_damage};
pub(crate) use feedback::take_presentation_feedback;
use geometry::physical_rect_from_rounded_edges;
use rounding::{
    ExtraDamage, RoundedBorderRenderElement, RoundedColorRenderElement,
    RoundedRescaledSurfaceRenderElement, RoundedSurfaceRenderElement, RoundedTextureRenderElement,
    expanded_radius, fitted_radius, shaders, will_clip,
};
pub(crate) use snapshot::SceneSnapshotCache;
use snapshot::{SnapshotRefresh, SnapshotSurfacePresentation};

const CURSOR_OUTLINE_SIZE: (i32, i32) = (14, 20);
const CURSOR_FILL_SIZE: (i32, i32) = (10, 16);
const CURSOR_FILL_OFFSET: (i32, i32) = (2, 2);

render_elements! {
    pub(crate) SceneRenderElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Blur=BlurRenderElement,
    ClippedSurface=CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    FullDamageClippedSurface=FullCommitDamage<CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    RoundedSurface=RoundedSurfaceRenderElement,
    FullDamageRoundedSurface=FullCommitDamage<RoundedSurfaceRenderElement>,
    RescaledSurface=RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    ClippedRescaledSurface=CropRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    FullDamageClippedRescaledSurface=FullCommitDamage<CropRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>>,
    RoundedRescaledSurface=RoundedRescaledSurfaceRenderElement,
    FullDamageRoundedRescaledSurface=FullCommitDamage<RoundedRescaledSurfaceRenderElement>,
    RoundedSnapshotTexture=RoundedTextureRenderElement,
    ClippedRoundedSnapshotTexture=CropRenderElement<RoundedTextureRenderElement>,
    RoundedColor=RoundedColorRenderElement,
    RoundedBorder=RoundedBorderRenderElement,
    Damage=ExtraDamage,
    RescaledCursor=ScaledXwaylandCursor,
    SnapshotTexture=CropRenderElement<TextureRenderElement<GlesTexture>>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Solid=SolidColorRenderElement,
}

#[derive(Clone)]
pub(crate) struct CursorSnapshot {
    pub(crate) location: Point<f64, Logical>,
    pub(crate) image: CursorImageStatus,
    pub(crate) theme: CursorThemeSnapshot,
    pub(crate) dnd_icon: Option<DndIconSnapshot>,
}

#[derive(Clone)]
pub(crate) struct DndIconSnapshot {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<f64, Logical>,
}

pub(crate) struct CursorRenderer {
    fallback: MemoryRenderBuffer,
    outline: SolidColorBuffer,
    fill: SolidColorBuffer,
    scene_snapshots: Rc<SceneSnapshotCache>,
    white: MemoryRenderBuffer,
    optimized_blur: RefCell<OptimizedBlurCache>,
    alpha_masks: RefCell<AlphaMaskCache>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RenderTarget {
    Display,
    Capture { include_cursor: bool },
}

#[derive(Clone, Copy)]
pub(crate) struct SceneOutput<'a> {
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) name: &'a str,
    pub(crate) scale: f64,
    pub(crate) transform: Transform,
    pub(crate) clear_color: [f32; 4],
    pub(crate) target: RenderTarget,
}

impl RenderTarget {
    fn includes_cursor(self) -> bool {
        matches!(
            self,
            Self::Display
                | Self::Capture {
                    include_cursor: true
                }
        )
    }
}

impl CursorRenderer {
    pub(crate) fn new() -> Self {
        Self::with_snapshot_cache(Rc::new(SceneSnapshotCache::new()))
    }

    pub(crate) fn with_snapshot_cache(scene_snapshots: Rc<SceneSnapshotCache>) -> Self {
        Self {
            fallback: fallback_cursor_buffer(),
            outline: SolidColorBuffer::new(CURSOR_OUTLINE_SIZE, Color32F::BLACK),
            fill: SolidColorBuffer::new(CURSOR_FILL_SIZE, [1.0, 1.0, 1.0, 1.0]),
            scene_snapshots,
            white: white_pixel_buffer(),
            optimized_blur: RefCell::new(OptimizedBlurCache::default()),
            alpha_masks: RefCell::new(AlphaMaskCache::default()),
        }
    }

    pub(crate) fn scene_elements(
        &self,
        renderer: &mut GlesRenderer,
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        output: SceneOutput<'_>,
    ) -> Vec<SceneRenderElement> {
        self.alpha_masks.borrow_mut().begin_frame();
        let active_snapshot_transitions = scene
            .iter()
            .flat_map(|element| {
                let mut transitions = Vec::with_capacity(3);
                match element {
                    SceneElement::Snapshot(snapshot) => {
                        transitions.extend(snapshot.transition);
                        transitions.extend(snapshot.source_transition);
                    }
                    SceneElement::Animated(animated) => {
                        if let SceneElement::Snapshot(snapshot) = animated.base.as_ref() {
                            transitions.extend(snapshot.transition);
                            transitions.extend(snapshot.source_transition);
                            transitions.extend(animated.projections.first().and_then(
                                |(_, projection)| {
                                    matches!(
                                        projection.family,
                                        AnimationFamily::Close | AnimationFamily::Resize
                                    )
                                    .then_some(projection.transition)
                                },
                            ));
                        }
                    }
                    _ => {}
                }
                transitions
            })
            .collect::<Vec<_>>();
        // A replacement resize must inherit the exact frozen source owned by
        // the last submitted transition before retention drops that retired
        // transition ID. Prepare every snapshot lineage from the complete
        // scene because the first output rendered may not be one intersected
        // by the replacement transition.
        for element in scene {
            let SceneElement::Animated(animated) = element else {
                continue;
            };
            if !matches!(animated.base.as_ref(), SceneElement::Snapshot(_)) {
                continue;
            }
            let Some((output_name, _)) = animated.projections.first() else {
                continue;
            };
            let Some(SceneElement::Snapshot(snapshot)) = element.projected_for_output(output_name)
            else {
                continue;
            };
            self.scene_snapshots.prepare_frozen(&snapshot);
        }
        self.scene_snapshots
            .retain_frozen(&active_snapshot_transitions);
        let refresh_snapshots = output.target == RenderTarget::Display;
        let mut snapshot_refresh = SnapshotRefresh::new(refresh_snapshots, output.name);
        if refresh_snapshots && !active_snapshot_transitions.is_empty() {
            // Retain from the complete logical scene before per-output
            // projection. An animated owner can have no projection for this
            // output while another output is still submitting its cleanup
            // frame; filtering first would make the stable source disappear.
            for owner in scene.iter().filter_map(SceneElement::snapshot_owner) {
                snapshot_refresh.retain(owner);
            }
        }
        let mut projected_scene = scene
            .iter()
            .filter_map(|element| element.projected_for_output(output.name))
            .collect::<Vec<_>>();
        let failed_snapshots = projected_scene
            .iter()
            .filter_map(|element| {
                let SceneElement::Snapshot(snapshot) = element else {
                    return None;
                };
                let transition = snapshot.transition?;
                (!self.scene_snapshots.snapshot_ready(renderer, snapshot))
                    .then_some(snapshot.failure_group.unwrap_or(transition))
            })
            .collect::<Vec<_>>();
        if !failed_snapshots.is_empty() {
            projected_scene = scene
                .iter()
                .filter_map(|element| {
                    element
                        .projected_for_output_with_failed_snapshots(output.name, &failed_snapshots)
                })
                .collect();
        }
        let optimized = self.prepare_optimized_blur(renderer, &projected_scene, output);
        let mut elements = if output.target.includes_cursor() {
            self.cursor_elements(renderer, cursor, output.geometry, output.scale)
        } else {
            Vec::new()
        };
        if output.target.includes_cursor()
            && let Some(icon) = cursor.dnd_icon.as_ref()
        {
            elements.extend(self.dnd_icon_elements(renderer, icon, output.geometry, output.scale));
        }
        for element in &projected_scene {
            if !element.visible_on_output(output.name, output.geometry) {
                if refresh_snapshots
                    && let SceneElement::Surface(surface) = element
                    && let Some(owner) = surface.snapshot_owner
                    && active_snapshot_transitions.is_empty()
                    && let Some(clip) = surface.clip
                {
                    // No client-sized texture is allocated: this only
                    // imports or refcounts the client's natural buffer for
                    // a later renderer-owned freeze.
                    let surface_nodes =
                        surface_tree::snapshot(renderer, surface, output.geometry, output.scale);
                    snapshot_refresh.cache_surface(
                        Some(owner),
                        renderer,
                        surface_nodes.iter(),
                        output.scale,
                        SnapshotSurfacePresentation {
                            clip: physical_rect_from_rounded_edges(
                                clip,
                                output.geometry,
                                output.scale,
                            ),
                            rounding: surface.rounding.map(|rounding| {
                                (
                                    Rectangle::new(
                                        (rounding.geometry.loc - output.geometry.loc).to_f64(),
                                        rounding.geometry.size.to_f64(),
                                    ),
                                    fitted_radius(rounding.radius, rounding.geometry.size.to_f64()),
                                )
                            }),
                            opacity: surface.opacity,
                        },
                    );
                }
                continue;
            }
            match element {
                SceneElement::Blur(effect) => {
                    let mut alpha_masks = self.alpha_masks.borrow_mut();
                    if let Some(element) = blur::render_element(
                        renderer,
                        effect,
                        output.geometry,
                        output.scale,
                        optimized.as_ref(),
                        Some(&mut alpha_masks),
                    ) {
                        elements.push(element.into());
                    }
                }
                SceneElement::Snapshot(snapshot) => {
                    snapshot_refresh.retain(snapshot.view_id);
                    elements.extend(self.scene_snapshots.render(
                        renderer,
                        snapshot,
                        output.geometry,
                        output.scale,
                        &self.white,
                    ));
                }
                SceneElement::Border(border) => {
                    let shape = Rectangle::new(
                        (border.shape.loc - output.geometry.loc).to_f64(),
                        border.shape.size.to_f64(),
                    );
                    let content_size = smithay::utils::Size::from((
                        (border.shape.size.w - border.width.saturating_mul(2)).max(0) as f64,
                        (border.shape.size.h - border.width.saturating_mul(2)).max(0) as f64,
                    ));
                    let radius = fitted_radius(border.content_radius, content_size);
                    let outer_radius = expanded_radius(radius, border.width as f32, shape.size);
                    let inset = f64::from(border.width);
                    let inner_shape = Rectangle::new(
                        (shape.loc.x + inset, shape.loc.y + inset).into(),
                        content_size,
                    );
                    let (_, color_shader, border_shader) = shaders(renderer);
                    if !border.content_radius.is_zero() && border_shader.is_some() {
                        if !border.primary {
                            continue;
                        }
                        let geometry = physical_rect_from_rounded_edges(
                            border.shape,
                            output.geometry,
                            output.scale,
                        );
                        snapshot_refresh.cache_border(
                            border.snapshot_owner,
                            border.clone(),
                            geometry,
                            shape,
                            outer_radius,
                            Some((inner_shape, radius)),
                        );
                        if let Ok(inner) = MemoryRenderBufferRenderElement::from_buffer(
                            renderer,
                            geometry.loc.to_f64(),
                            &self.white,
                            None,
                            Some(Rectangle::from_size((1.0, 1.0).into())),
                            Some(border.shape.size),
                            Kind::Unspecified,
                        ) {
                            elements.push(
                                RoundedBorderRenderElement::new(
                                    inner,
                                    border.id.clone(),
                                    border.commit,
                                    border.color * border.opacity,
                                    geometry,
                                    shape,
                                    inner_shape,
                                    outer_radius,
                                    radius,
                                    output.scale,
                                    border_shader.unwrap_or_else(|| unreachable!()),
                                )
                                .into(),
                            );
                        }
                        continue;
                    }

                    let geometry = physical_rect_from_rounded_edges(
                        border.geometry,
                        output.geometry,
                        output.scale,
                    );
                    snapshot_refresh.cache_border(
                        border.snapshot_owner,
                        border.clone(),
                        geometry,
                        shape,
                        outer_radius,
                        None,
                    );
                    if border.content_radius.is_zero() || color_shader.is_none() {
                        elements.push(
                            SolidColorRenderElement::new(
                                border.id.clone(),
                                geometry,
                                border.commit,
                                border.color * border.opacity,
                                Kind::Unspecified,
                            )
                            .into(),
                        );
                    } else if let Ok(inner) = MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        &self.white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(border.geometry.size),
                        Kind::Unspecified,
                    ) {
                        elements.push(
                            RoundedColorRenderElement::new(
                                inner,
                                border.id.clone(),
                                border.commit,
                                border.color * border.opacity,
                                shape,
                                outer_radius,
                                output.scale,
                                color_shader.unwrap_or_else(|| unreachable!()),
                            )
                            .into(),
                        );
                    }
                }
                SceneElement::Solid(solid) => elements.push(
                    SolidColorRenderElement::from_buffer(
                        &solid.buffer,
                        (solid.location - output.geometry.loc)
                            .to_physical_precise_round(output.scale),
                        output.scale,
                        1.0,
                        Kind::Unspecified,
                    )
                    .into(),
                ),
                SceneElement::Memory(memory) => {
                    let location: Point<i32, Physical> = (memory.location - output.geometry.loc)
                        .to_physical_precise_round(output.scale);
                    if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        location.to_f64(),
                        &memory.buffer,
                        None,
                        None,
                        None,
                        Kind::Unspecified,
                    ) {
                        elements.push(element.into());
                    }
                }
                SceneElement::Surface(surface) => {
                    let clip = surface
                        .clip
                        .unwrap_or(output.geometry)
                        .intersection(output.geometry);
                    let Some(clip) = clip else {
                        continue;
                    };
                    let local_clip =
                        physical_rect_from_rounded_edges(clip, output.geometry, output.scale);
                    let surface_nodes = surface_tree::render(
                        renderer,
                        surface,
                        output.geometry,
                        output.scale,
                        optimized.as_ref(),
                    );
                    snapshot_refresh.cache_surface(
                        surface.snapshot_owner,
                        renderer,
                        surface_nodes.iter().map(|node| &node.surface),
                        output.scale,
                        SnapshotSurfacePresentation {
                            clip: local_clip,
                            rounding: surface.rounding.map(|rounding| {
                                (
                                    Rectangle::new(
                                        (rounding.geometry.loc - output.geometry.loc).to_f64(),
                                        rounding.geometry.size.to_f64(),
                                    ),
                                    fitted_radius(rounding.radius, rounding.geometry.size.to_f64()),
                                )
                            }),
                            opacity: surface.opacity,
                        },
                    );
                    let full_commit_damage =
                        requires_full_commit_damage(surface.damage_policy, output.scale);
                    let rounding = surface.rounding.map(|rounding| {
                        let shape = Rectangle::new(
                            (rounding.geometry.loc - output.geometry.loc).to_f64(),
                            rounding.geometry.size.to_f64(),
                        );
                        (shape, fitted_radius(rounding.radius, shape.size))
                    });
                    let (surface_shader, color_shader, _) = if rounding.is_some() {
                        shaders(renderer)
                    } else {
                        (None, None, None)
                    };
                    for node in surface_nodes {
                        let element = node.surface;
                        let rendered = (|| {
                            if let Some(visual_scale) = surface.visual_scale {
                                let origin = (visual_scale.origin - output.geometry.loc.to_f64())
                                    .to_physical_precise_round(output.scale);
                                if let Some((shape, radius)) = rounding
                                    && will_clip(&element, output.scale, shape, radius)
                                    && matches!(
                                        element.texture(),
                                        smithay::backend::renderer::element::surface::WaylandSurfaceTexture::Texture(_)
                                    )
                                    && surface_shader.is_some()
                                {
                                    let rounded = RoundedRescaledSurfaceRenderElement::from_surface(
                                        element,
                                        origin,
                                        visual_scale.factor,
                                        output.scale,
                                        shape,
                                        radius,
                                        surface_shader.clone().unwrap_or_else(|| unreachable!()),
                                    );
                                    return Some(if full_commit_damage {
                                        FullCommitDamage::new(rounded).into()
                                    } else {
                                        rounded.into()
                                    });
                                }
                                let element = RescaleRenderElement::from_element(
                                    element,
                                    origin,
                                    visual_scale.factor,
                                );
                                let element = CropRenderElement::from_element(
                                    element,
                                    output.scale,
                                    local_clip,
                                )?;
                                return Some(if full_commit_damage {
                                    FullCommitDamage::new(element).into()
                                } else {
                                    element.into()
                                });
                            }
                            if let Some((shape, radius)) = rounding
                                && will_clip(&element, output.scale, shape, radius)
                            {
                                match element.texture() {
                                smithay::backend::renderer::element::surface::WaylandSurfaceTexture::Texture(_)
                                    if surface_shader.is_some() =>
                                {
                                    let rounded = RoundedSurfaceRenderElement::from_surface(
                                        element,
                                        output.scale,
                                        shape,
                                        radius,
                                        surface_shader.clone().unwrap_or_else(|| unreachable!()),
                                    );
                                    return Some(if full_commit_damage {
                                        FullCommitDamage::new(rounded).into()
                                    } else {
                                        rounded.into()
                                    });
                                }
                                smithay::backend::renderer::element::surface::WaylandSurfaceTexture::SolidColor(color)
                                    if color_shader.is_some() =>
                                {
                                    let geometry = element.geometry(output.scale.into());
                                    let inner = MemoryRenderBufferRenderElement::from_buffer(
                                        renderer,
                                        geometry.loc.to_f64(),
                                        &self.white,
                                        None,
                                        Some(Rectangle::from_size((1.0, 1.0).into())),
                                        Some(element.view().dst),
                                        Kind::Unspecified,
                                    ).ok()?;
                                    let rounded = RoundedColorRenderElement::new(
                                        inner,
                                        element.id().clone(),
                                        element.current_commit(),
                                        *color * element.alpha(),
                                        shape,
                                        radius,
                                        output.scale,
                                        color_shader.clone().unwrap_or_else(|| unreachable!()),
                                    );
                                    return Some(rounded.into());
                                }
                                _ => {}
                            }
                            }
                            let element =
                                CropRenderElement::from_element(element, output.scale, local_clip)?;
                            Some(if full_commit_damage {
                                FullCommitDamage::new(element).into()
                            } else {
                                element.into()
                            })
                        })();
                        if let Some(rendered) = rendered {
                            elements.push(rendered);
                        }
                        if let Some(effect) = node.blur {
                            elements.push(effect.into());
                        }
                    }
                }
                SceneElement::Damage(damage) => {
                    let geometry = physical_rect_from_rounded_edges(
                        damage.geometry,
                        output.geometry,
                        output.scale,
                    );
                    elements
                        .push(ExtraDamage::new(damage.id.clone(), damage.commit, geometry).into());
                }
                SceneElement::Animated(_) => unreachable!("scene was projected per output"),
            }
        }
        self.alpha_masks.borrow_mut().finish_frame();
        self.scene_snapshots.finish_refresh(snapshot_refresh);
        elements
    }

    pub(crate) fn release_scene_resources(&self) {
        self.optimized_blur.borrow_mut().release();
        self.alpha_masks.borrow_mut().release();
        self.scene_snapshots.release();
    }

    pub(crate) fn optimized_blur_stats(&self) -> OptimizedBlurStats {
        self.optimized_blur.borrow().stats()
    }
}

impl CursorRenderer {
    fn dnd_icon_elements(
        &self,
        renderer: &mut GlesRenderer,
        icon: &DndIconSnapshot,
        output_geometry: Rectangle<i32, Logical>,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        if !icon.surface.alive() {
            return Vec::new();
        }
        let location: Point<i32, Logical> =
            (icon.location - output_geometry.loc.to_f64()).to_i32_round();
        render_elements_from_surface_tree::<
            GlesRenderer,
            WaylandSurfaceRenderElement<GlesRenderer>,
        >(
            renderer,
            &icon.surface,
            location.to_physical_precise_round(output_scale),
            output_scale,
            1.0,
            Kind::Unspecified,
        )
        .into_iter()
        .map(SceneRenderElement::from)
        .collect()
    }

    fn cursor_elements(
        &self,
        renderer: &mut GlesRenderer,
        cursor: &CursorSnapshot,
        output_geometry: Rectangle<i32, Logical>,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        if !output_geometry.contains(cursor.location.to_i32_round()) {
            return Vec::new();
        }

        let local = cursor.location - output_geometry.loc.to_f64();
        match &cursor.image {
            CursorImageStatus::Hidden => Vec::new(),
            CursorImageStatus::Surface(surface) if surface.alive() => {
                let hotspot = cursor_surface_hotspot(surface);
                let location: Point<i32, Logical> = (local - hotspot.to_f64()).to_i32_round();
                let elements = render_elements_from_surface_tree::<
                    GlesRenderer,
                    WaylandSurfaceRenderElement<GlesRenderer>,
                >(
                    renderer,
                    surface,
                    location.to_physical_precise_round(output_scale),
                    output_scale,
                    1.0,
                    Kind::Cursor,
                )
                .into_iter();
                let client_scale = surface_client_scale(surface);
                let native_size = cursor.theme.x11_target_size(client_scale);
                if client_scale == 1.0 {
                    elements.map(SceneRenderElement::from).collect()
                } else {
                    let origin = local.to_physical_precise_round(output_scale);
                    let program = scale_shader(renderer);
                    elements
                        .map(|element| {
                            let scale =
                                scale_for_buffer(client_scale, element.buffer_size(), native_size);
                            if scale == 1.0 {
                                element.into()
                            } else {
                                ScaledXwaylandCursor::new(element, origin, scale, program.clone())
                                    .into()
                            }
                        })
                        .collect()
                }
            }
            CursorImageStatus::Named(icon) => cursor
                .theme
                .frame(*icon, output_scale.ceil() as i32)
                .and_then(|(frame, _)| {
                    let location: Point<i32, Logical> = (local - frame.hotspot).to_i32_round();
                    let physical_location: Point<i32, Physical> =
                        location.to_physical_precise_round(output_scale);
                    MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        physical_location.to_f64(),
                        &frame.buffer,
                        None,
                        None,
                        None,
                        Kind::Cursor,
                    )
                    .ok()
                    .map(|element| vec![element.into()])
                })
                .unwrap_or_else(|| {
                    self.fallback_elements(renderer, local.to_i32_round(), output_scale)
                }),
            CursorImageStatus::Surface(_) => {
                self.fallback_elements(renderer, local.to_i32_round(), output_scale)
            }
        }
    }

    fn fallback_elements(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<i32, Logical>,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        let physical_location: Point<i32, Physical> =
            location.to_physical_precise_round(output_scale);
        if let Ok(element) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            physical_location.to_f64(),
            &self.fallback,
            None,
            None,
            None,
            Kind::Cursor,
        ) {
            return vec![element.into()];
        }
        let fill_location = location + Point::from(CURSOR_FILL_OFFSET);
        vec![
            SolidColorRenderElement::from_buffer(
                &self.fill,
                fill_location.to_physical_precise_round(output_scale),
                output_scale,
                1.0,
                Kind::Cursor,
            )
            .into(),
            SolidColorRenderElement::from_buffer(
                &self.outline,
                location.to_physical_precise_round(output_scale),
                output_scale,
                1.0,
                Kind::Cursor,
            )
            .into(),
        ]
    }
}

fn cursor_surface_hotspot(surface: &WlSurface) -> Point<i32, Logical> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .and_then(|data| data.lock().ok().map(|attributes| attributes.hotspot))
            .unwrap_or_default()
    })
}

pub(crate) fn output_geometry(
    location: Point<i32, Logical>,
    size: Size<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(location, size)
}

fn fallback_cursor_buffer() -> MemoryRenderBuffer {
    let mut pixels = vec![0_u8; (CURSOR_OUTLINE_SIZE.0 * CURSOR_OUTLINE_SIZE.1 * 4) as usize];
    for y in 0..CURSOR_OUTLINE_SIZE.1 {
        for x in 0..CURSOR_OUTLINE_SIZE.0 {
            let offset = ((y * CURSOR_OUTLINE_SIZE.0 + x) * 4) as usize;
            let fill = x >= CURSOR_FILL_OFFSET.0
                && x < CURSOR_FILL_OFFSET.0 + CURSOR_FILL_SIZE.0
                && y >= CURSOR_FILL_OFFSET.1
                && y < CURSOR_FILL_OFFSET.1 + CURSOR_FILL_SIZE.1;
            let color = if fill { 255 } else { 0 };
            pixels[offset..offset + 4].copy_from_slice(&[color, color, color, 255]);
        }
    }
    MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Argb8888,
        CURSOR_OUTLINE_SIZE,
        1,
        Transform::Normal,
        Some(vec![Rectangle::from_size(CURSOR_OUTLINE_SIZE.into())]),
    )
}

fn white_pixel_buffer() -> MemoryRenderBuffer {
    MemoryRenderBuffer::from_slice(
        &[255, 255, 255, 255],
        Fourcc::Argb8888,
        (1, 1),
        1,
        Transform::Normal,
        Some(vec![Rectangle::from_size((1, 1).into())]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_outputs_can_share_one_scene_snapshot_cache() {
        let cache = Rc::new(SceneSnapshotCache::new());
        let first = CursorRenderer::with_snapshot_cache(Rc::clone(&cache));
        let second = CursorRenderer::with_snapshot_cache(cache);

        assert!(Rc::ptr_eq(&first.scene_snapshots, &second.scene_snapshots));
    }
}
