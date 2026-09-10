use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};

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
                utils::CropRenderElement,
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
    cursor::CursorThemeSnapshot,
    protocol::surface_client_scale,
    shell::{BorderFill, SceneBorder, SceneElement, SceneViewImage},
};

mod animation_snapshot;
mod blur;
mod capture;
mod closing;
mod constant_alpha;
mod cursor_scale;
mod damage;
mod feedback;
#[cfg(test)]
mod framebuffer_effect_contract;
mod geometry;
mod opening;
mod optimized_source;
mod resize;
mod rounding;
mod shadow;
mod snapshot;
mod surface_tree;

use animation_snapshot::AnimationSnapshotCache;
pub(crate) use animation_snapshot::AnimationSnapshotStats;
use blur::{AlphaMaskCache, BlurRenderElement, OptimizedBlurCache};
pub(crate) use blur::{MAX_EXPANDED_RADIUS, OptimizedBlurStats};
pub(crate) use capture::{
    CaptureRenderContext, CaptureRenderError, capture_display_frame, finish_capture_readback,
    render_capture,
};
use closing::ClosingRenderCache;
pub(crate) use constant_alpha::surface_tree_constant_alpha_is_opaque;
use cursor_scale::{ScaledXwaylandCursor, scale_for_buffer, scale_shader};
use damage::{FullCommitDamage, requires_full_commit_damage};
pub(crate) use feedback::take_presentation_feedback;
use geometry::physical_rect_from_rounded_edges;
use opening::OpeningRenderCache;
use resize::{ResizeRenderCache, ResizeRenderOutcome};
use rounding::{
    ExtraDamage, RoundedBorderRenderElement, RoundedColorRenderElement,
    RoundedSurfaceRenderElement, RoundedTextureRenderElement, expanded_radius, fitted_radius,
    shaders, will_clip,
};
use shadow::ShadowRenderElement;
use snapshot::{SnapshotOutputSpace, SnapshotRefresh, SnapshotSurfacePresentation};

pub(crate) use snapshot::ViewImageCache;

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
    RoundedSnapshotTexture=RoundedTextureRenderElement,
    RoundedColor=RoundedColorRenderElement,
    RoundedBorder=RoundedBorderRenderElement,
    Shadow=ShadowRenderElement,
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
    closing: RefCell<ClosingRenderCache>,
    white: MemoryRenderBuffer,
    optimized_blur: RefCell<OptimizedBlurCache>,
    alpha_masks: RefCell<AlphaMaskCache>,
    animation_snapshots: RefCell<AnimationSnapshotCache>,
    opening: RefCell<OpeningRenderCache>,
    resize: RefCell<ResizeRenderCache>,
    closing_failed: Cell<bool>,
    profile_animations: bool,
}

struct PreparedBorder {
    element: SceneRenderElement,
    geometry: Rectangle<i32, Physical>,
    shape: Rectangle<f64, Logical>,
    outer_radius: [f32; 4],
    ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BorderPreparationRole {
    PrimaryRing,
    CoveredByPrimary,
    Ordinary,
}

fn border_preparation_role(
    has_rounded_ring: bool,
    primary: bool,
    primary_shader_available: bool,
) -> BorderPreparationRole {
    if !has_rounded_ring || !primary_shader_available {
        BorderPreparationRole::Ordinary
    } else if primary {
        BorderPreparationRole::PrimaryRing
    } else {
        BorderPreparationRole::CoveredByPrimary
    }
}

fn prepare_border_element(
    renderer: &mut GlesRenderer,
    white: &MemoryRenderBuffer,
    border: &SceneBorder,
    output: SceneOutput<'_>,
) -> Result<Option<PreparedBorder>, ()> {
    let shape = Rectangle::new(
        (border.shape.loc - output.geometry.loc).to_f64(),
        border.shape.size.to_f64(),
    );
    // The hole is the content rectangle itself, not `shape` inset by one
    // nominal width: a whole-object scale rounds the two rectangles apart, and
    // insetting uniformly then leaves the ring a pixel short of the content it
    // encloses. `width` stays the nominal thickness the outer radius expands
    // by, where a pixel either way is invisible.
    let content_size = border.content.size.to_f64();
    let radius = fitted_radius(border.content_radius, content_size);
    let outer_radius = expanded_radius(radius, border.width as f32, shape.size);
    let inner_shape = Rectangle::new(
        (border.content.loc - output.geometry.loc).to_f64(),
        content_size,
    );
    if let crate::shell::SceneFillKind::Shadow {
        reach,
        power,
        radius: shape_radius,
    } = border.kind
    {
        // Both radii arrive resolved: the shape's is the owner's outer radius
        // scaled, which no expansion by a width could produce, and the hole's
        // is that outer radius itself
        return prepare_shadow_element(
            renderer,
            white,
            border,
            output,
            shape,
            fitted_radius(shape_radius, shape.size),
            inner_shape,
            radius,
            reach,
            power,
        );
    }
    let (_, color_shader, border_shader) = shaders(renderer);
    match border_preparation_role(
        !border.content_radius.is_zero() && border.kind == crate::shell::SceneFillKind::Ring,
        border.primary,
        border_shader.is_some(),
    ) {
        BorderPreparationRole::CoveredByPrimary => {
            return Ok(None);
        }
        BorderPreparationRole::PrimaryRing => {
            let border_shader = border_shader.unwrap_or_else(|| {
                unreachable!("PrimaryRing is chosen only when the shader is present")
            });
            let geometry =
                physical_rect_from_rounded_edges(border.shape, output.geometry, output.scale);
            let Ok(inner) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                geometry.loc.to_f64(),
                white,
                None,
                Some(Rectangle::from_size((1.0, 1.0).into())),
                Some(border.shape.size),
                Kind::Unspecified,
            ) else {
                return Err(());
            };
            return Ok(Some(PreparedBorder {
                element: RoundedBorderRenderElement::new(
                    inner,
                    border.id.clone(),
                    border.commit,
                    border.fill,
                    geometry,
                    shape,
                    inner_shape,
                    outer_radius,
                    radius,
                    output.scale,
                    border_shader,
                )
                .into(),
                geometry,
                shape,
                outer_radius,
                ring: Some((inner_shape, radius)),
            }));
        }
        BorderPreparationRole::Ordinary => {}
    }

    let geometry = physical_rect_from_rounded_edges(border.geometry, output.geometry, output.scale);
    // A gradient needs the shader whatever the corner radius is: the four
    // strips are separate elements, and only the shader can paint each from the
    // one outer rectangle they share
    let shaped =
        color_shader.is_some() && (!border.content_radius.is_zero() || !border.fill.is_solid());
    let element = if !shaped {
        SolidColorRenderElement::new(
            border.id.clone(),
            geometry,
            border.commit,
            border.fill.solid_color(),
            Kind::Unspecified,
        )
        .into()
    } else {
        let Ok(inner) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            geometry.loc.to_f64(),
            white,
            None,
            Some(Rectangle::from_size((1.0, 1.0).into())),
            Some(border.geometry.size),
            Kind::Unspecified,
        ) else {
            return Err(());
        };
        RoundedColorRenderElement::new(
            inner,
            border.id.clone(),
            border.commit,
            border.fill,
            shape,
            outer_radius,
            output.scale,
            color_shader
                .unwrap_or_else(|| unreachable!("a shaped border requires the color shader")),
        )
        .into()
    };
    Ok(Some(PreparedBorder {
        element,
        geometry,
        shape,
        outer_radius,
        ring: None,
    }))
}

/// Prepares the falloff behind one owner
#[expect(
    clippy::too_many_arguments,
    reason = "one shaped fill needs its buffer, its shape, its falloff and its output"
)]
fn prepare_shadow_element(
    renderer: &mut GlesRenderer,
    white: &MemoryRenderBuffer,
    border: &SceneBorder,
    output: SceneOutput<'_>,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
    hole: Rectangle<f64, Logical>,
    hole_radius: [f32; 4],
    reach: i32,
    power: u8,
) -> Result<Option<PreparedBorder>, ()> {
    let Some(program) = rounding::shadow_shader(renderer) else {
        return Ok(None);
    };
    let geometry = physical_rect_from_rounded_edges(border.geometry, output.geometry, output.scale);
    let Ok(inner) = MemoryRenderBufferRenderElement::from_buffer(
        renderer,
        geometry.loc.to_f64(),
        white,
        None,
        Some(Rectangle::from_size((1.0, 1.0).into())),
        Some(border.geometry.size),
        Kind::Unspecified,
    ) else {
        return Err(());
    };
    Ok(Some(PreparedBorder {
        element: ShadowRenderElement::new(
            inner,
            border.id.clone(),
            border.commit,
            border.fill,
            geometry,
            shape,
            radius,
            hole,
            hole_radius,
            reach as f32,
            f32::from(power),
            output.scale,
            program,
        )
        .into(),
        geometry,
        shape,
        outer_radius: radius,
        // The snapshot cache stores a shadow's hole where it stores a ring's
        // content, both being an inner shape the fill is not drawn inside
        ring: Some((hole, hole_radius)),
    }))
}

/// Draws one shaped fill above whatever a transition has already submitted
fn push_dim_element(
    elements: &mut Vec<SceneRenderElement>,
    renderer: &mut GlesRenderer,
    white: &MemoryRenderBuffer,
    dim: Option<&SceneBorder>,
    output: SceneOutput<'_>,
    snapshot: (
        &mut snapshot::SnapshotRefresh,
        &snapshot::SnapshotOutputSpace,
    ),
) {
    let Some(dim) = dim else {
        return;
    };
    let Ok(Some(prepared)) = prepare_border_element(renderer, white, dim, output) else {
        return;
    };
    let (refresh, space) = snapshot;
    refresh.cache_border(
        dim.snapshot_owner,
        dim.clone(),
        space,
        prepared.geometry,
        prepared.shape,
        prepared.outer_radius,
        prepared.ring,
    );
    elements.push(prepared.element);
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

/// Whether the opt-in render profile counters are enabled for this session.
pub(crate) fn profile_render() -> bool {
    std::env::var_os("SWEETS_PROFILE_RENDER")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

impl CursorRenderer {
    pub(crate) fn new() -> Self {
        let profile_animations = profile_render();
        Self {
            fallback: fallback_cursor_buffer(),
            outline: SolidColorBuffer::new(CURSOR_OUTLINE_SIZE, Color32F::BLACK),
            fill: SolidColorBuffer::new(CURSOR_FILL_SIZE, [1.0, 1.0, 1.0, 1.0]),
            closing: RefCell::new(ClosingRenderCache::default()),
            white: white_pixel_buffer(),
            optimized_blur: RefCell::new(OptimizedBlurCache::default()),
            alpha_masks: RefCell::new(AlphaMaskCache::default()),
            animation_snapshots: RefCell::new(AnimationSnapshotCache::default()),
            opening: RefCell::new(OpeningRenderCache::default()),
            resize: RefCell::new(ResizeRenderCache::default()),
            closing_failed: Cell::new(false),
            profile_animations,
        }
    }

    pub(crate) fn scene_elements(
        &self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        output: SceneOutput<'_>,
    ) -> Vec<SceneRenderElement> {
        self.alpha_masks.borrow_mut().begin_frame();
        self.opening.borrow_mut().begin_frame(output.name);
        self.closing.borrow_mut().begin_frame(output.name);
        self.resize.borrow_mut().begin_frame(output.name);
        let optimized = self.prepare_optimized_blur(renderer, scene, output);
        // Prepare every resize member before emitting any of them. If one
        // snapshot/shader path fails, the complete relayout frame uses ready
        // live targets instead of mixing successful animated siblings with one
        // fallback endpoint.
        let mut prepared_resizes = scene
            .iter()
            .filter_map(|element| match element {
                SceneElement::Resize(resize)
                    if element.visible_on_output(output.name, output.geometry) =>
                {
                    let rendered = self.resize.borrow_mut().render(
                        renderer,
                        &mut self.animation_snapshots.borrow_mut(),
                        views,
                        resize,
                        output,
                    );
                    Some((resize.view_id, resize.generation, Some(rendered)))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut prepared_openings = scene
            .iter()
            .filter_map(|element| match element {
                SceneElement::OpenFade(open)
                    if element.visible_on_output(output.name, output.geometry) =>
                {
                    let rendered = self.opening.borrow_mut().render(
                        renderer,
                        &mut self.animation_snapshots.borrow_mut(),
                        &self.white,
                        open,
                        output,
                    );
                    Some((open.view_id, open.generation, rendered))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let animation_batch_failed =
            self.resize.borrow().has_failed() || self.opening.borrow().has_failed();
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
        let refresh_snapshots = output.target == RenderTarget::Display;
        let snapshot_space: SnapshotOutputSpace = output.into();
        let mut snapshot_refresh = SnapshotRefresh::new(refresh_snapshots);
        let mut queue = scene.iter().cloned().collect::<VecDeque<_>>();
        while let Some(element) = queue.pop_front() {
            if !element.visible_on_output(output.name, output.geometry) {
                continue;
            }
            match &element {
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
                SceneElement::CloseFade(close) => {
                    snapshot_refresh.retain(close.image);
                    let rendered = self.closing.borrow_mut().render(
                        renderer,
                        views,
                        close,
                        output,
                        &self.white,
                    );
                    if let Some(rendered) = rendered {
                        elements.extend(rendered);
                        // Below the image and below the effects captured
                        // with it, so nothing a close carries is drawn over
                        // the image casting it
                        for element in close
                            .effects
                            .iter()
                            .cloned()
                            .map(SceneElement::Blur)
                            .chain(close.shadow.iter().cloned().map(SceneElement::Border))
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                        {
                            queue.push_front(element);
                        }
                    } else if close.failure_is_fatal && output.target == RenderTarget::Display {
                        self.closing_failed.set(true);
                    }
                }
                SceneElement::OpenFade(open) => {
                    let rendered = prepared_openings
                        .iter_mut()
                        .find(|(view_id, generation, _)| {
                            *view_id == open.view_id && *generation == open.generation
                        })
                        .and_then(|(_, _, rendered)| rendered.take());
                    let succeeded = rendered.is_some() && !animation_batch_failed;
                    if succeeded {
                        push_dim_element(
                            &mut elements,
                            renderer,
                            &self.white,
                            open.dim.as_ref(),
                            output,
                            (&mut snapshot_refresh, &snapshot_space),
                        );
                    }
                    if succeeded && let Some(rendered) = rendered {
                        elements.push(rendered);
                    }
                    let mut support = if succeeded {
                        open.protocol_blurs
                            .iter()
                            .cloned()
                            .map(SceneElement::Blur)
                            .chain(open.blur.iter().cloned().map(SceneElement::Blur))
                            .chain(open.borders.iter().cloned().map(SceneElement::Border))
                            .chain(open.shadow.iter().cloned().map(SceneElement::Border))
                            .collect::<Vec<_>>()
                    } else {
                        let mut destination = open.destination.clone();
                        destination.image = SceneViewImage::Refresh(open.view_id.into());
                        // The fallback paints the destination surface, so its
                        // dim goes above that surface rather than under it
                        let mut fallback = open
                            .fallback_dim
                            .iter()
                            .cloned()
                            .map(SceneElement::Border)
                            .collect::<Vec<_>>();
                        fallback.push(SceneElement::Surface(destination));
                        if let Some(blur) = open.fallback_blur.clone() {
                            fallback.push(SceneElement::Blur(blur));
                        }
                        fallback.extend(
                            open.fallback_borders
                                .iter()
                                .cloned()
                                .map(SceneElement::Border)
                                .chain(
                                    open.fallback_shadow
                                        .iter()
                                        .cloned()
                                        .map(SceneElement::Border),
                                ),
                        );
                        fallback
                    };
                    while let Some(element) = support.pop() {
                        queue.push_front(element);
                    }
                }
                SceneElement::Resize(resize) => {
                    // A resize samples the view's cached image, and the view
                    // it is drawing is not cacheable while it travels: a
                    // window carried across the seam is presented on the
                    // output it is arriving at long before its rectangle is
                    // wholly there. Retiring the image underneath it is what
                    // left the moved window with nothing to resize out of.
                    snapshot_refresh.retain(resize.view_id.into());
                    let outcome = prepared_resizes
                        .iter_mut()
                        .find(|(view_id, generation, _)| {
                            *view_id == resize.view_id && *generation == resize.generation
                        })
                        .and_then(|(_, _, outcome)| outcome.take());
                    // No part of this resize is on this output, so it draws
                    // nothing here. Falling back would paint the destination
                    // surface, its blur and its borders at the target slot on
                    // an output the window has not reached - a bordered,
                    // blurred, empty box.
                    if outcome.as_ref().is_some_and(ResizeRenderOutcome::is_absent) {
                        continue;
                    }
                    let rendered = outcome.and_then(ResizeRenderOutcome::element);
                    let succeeded = rendered.is_some() && !animation_batch_failed;
                    if succeeded {
                        push_dim_element(
                            &mut elements,
                            renderer,
                            &self.white,
                            resize.dim.as_ref(),
                            output,
                            (&mut snapshot_refresh, &snapshot_space),
                        );
                    }
                    if succeeded && let Some(rendered) = rendered {
                        elements.push(rendered);
                    }
                    let mut support = if succeeded {
                        resize
                            .protocol_blurs
                            .iter()
                            .cloned()
                            .map(SceneElement::Blur)
                            .chain(resize.blur.iter().cloned().map(SceneElement::Blur))
                            .chain(resize.borders.iter().cloned().map(SceneElement::Border))
                            .chain(resize.shadow.iter().cloned().map(SceneElement::Border))
                            .collect::<Vec<_>>()
                    } else {
                        let mut destination = resize.destination.clone();
                        destination.image = SceneViewImage::Refresh(resize.view_id.into());
                        // The fallback paints the destination surface, so its
                        // dim goes above that surface rather than under it
                        let mut fallback = resize
                            .fallback_dim
                            .iter()
                            .cloned()
                            .map(SceneElement::Border)
                            .collect::<Vec<_>>();
                        fallback.push(SceneElement::Surface(destination));
                        if let Some(mut blur) = resize.blur.clone() {
                            blur.geometry = Rectangle::new(
                                resize.target_content.location.into(),
                                resize.target_content.size.into(),
                            );
                            blur.radius =
                                resize.destination.rounding.map_or_else(
                                    sweets_config::CornerRadius::default,
                                    |rounding| rounding.radius,
                                );
                            fallback.push(SceneElement::Blur(blur));
                        }
                        fallback.extend(
                            resize
                                .fallback_borders
                                .iter()
                                .cloned()
                                .map(SceneElement::Border)
                                .chain(
                                    resize
                                        .fallback_shadow
                                        .iter()
                                        .cloned()
                                        .map(SceneElement::Border),
                                ),
                        );
                        fallback
                    };
                    while let Some(element) = support.pop() {
                        queue.push_front(element);
                    }
                }
                SceneElement::Border(border) => {
                    if let Ok(Some(prepared)) =
                        prepare_border_element(renderer, &self.white, border, output)
                    {
                        snapshot_refresh.cache_border(
                            border.snapshot_owner,
                            border.clone(),
                            &snapshot_space,
                            prepared.geometry,
                            prepared.shape,
                            prepared.outer_radius,
                            prepared.ring,
                        );
                        elements.push(prepared.element);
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
                    // A view this frame is not a usable image of still keeps
                    // the one it has; see [`SceneViewImage::Retain`].
                    if let Some(retained) = surface.image.retained() {
                        snapshot_refresh.retain(retained);
                    }
                    snapshot_refresh.cache_surface(
                        surface.image.refreshed(),
                        renderer,
                        surface_nodes.iter().map(|node| &node.surface),
                        &snapshot_space,
                        SnapshotSurfacePresentation {
                            clip: local_clip,
                            // The window rectangle itself, without the output
                            // boundary `local_clip` carries: a transition
                            // source is cropped at the window, and a client
                            // that draws its own shadow commits a tree whose
                            // corner is outside it.
                            content: surface.clip.map(|content| {
                                physical_rect_from_rounded_edges(
                                    content,
                                    output.geometry,
                                    output.scale,
                                )
                            }),
                            rounding: surface.rounding.map(|rounding| {
                                (
                                    Rectangle::new(
                                        (rounding.geometry.loc - output.geometry.loc).to_f64(),
                                        rounding.geometry.size.to_f64(),
                                    ),
                                    fitted_radius(rounding.radius, rounding.geometry.size.to_f64()),
                                )
                            }),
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
                            if let Some((shape, radius)) = rounding
                                && will_clip(&element, output.scale, shape, radius)
                            {
                                match element.texture() {
                                smithay::backend::renderer::element::surface::WaylandSurfaceTexture::Texture(_)
                                    if surface_shader.is_some() =>
                                {
                                    let shader = surface_shader.clone().unwrap_or_else(|| {
                                        unreachable!("the arm is guarded on the surface shader")
                                    });
                                    let rounded = RoundedSurfaceRenderElement::from_surface(
                                        element,
                                        output.scale,
                                        shape,
                                        radius,
                                        shader,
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
                                    let shader = color_shader.clone().unwrap_or_else(|| {
                                        unreachable!("the arm is guarded on the color shader")
                                    });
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
                                        BorderFill::solid(*color * element.alpha()),
                                        shape,
                                        radius,
                                        output.scale,
                                        shader,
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
            }
        }
        self.alpha_masks.borrow_mut().finish_frame();
        self.opening.borrow_mut().finish_frame(
            &mut self.animation_snapshots.borrow_mut(),
            output.name,
            output.target,
        );
        self.closing
            .borrow_mut()
            .finish_frame(output.name, output.target);
        self.resize
            .borrow_mut()
            .finish_frame(&mut self.animation_snapshots.borrow_mut(), output.name);
        views.finish_refresh(snapshot_refresh, &snapshot_space);
        elements
    }

    pub(crate) fn accept_resize_frame(
        &self,
        renderer: &GlesRenderer,
        views: &ViewImageCache,
        output_name: &str,
    ) {
        self.resize
            .borrow_mut()
            .accept_output(renderer, views, output_name);
    }

    pub(crate) fn accept_opening_frame(
        &self,
        renderer: &GlesRenderer,
        views: &ViewImageCache,
        output_name: &str,
    ) {
        self.opening
            .borrow_mut()
            .accept_output(renderer, views, output_name);
    }

    pub(crate) fn take_resize_failure(&self) -> bool {
        self.resize.borrow_mut().take_failed()
    }

    pub(crate) fn take_opening_failure(&self) -> bool {
        self.opening.borrow_mut().take_failed()
    }

    pub(crate) fn take_closing_failure(&self) -> bool {
        self.closing_failed.replace(false)
    }

    pub(crate) fn release_optimized_blur(&self) {
        self.optimized_blur.borrow_mut().release();
        self.alpha_masks.borrow_mut().release();
    }

    pub(crate) fn optimized_blur_stats(&self) -> OptimizedBlurStats {
        self.optimized_blur.borrow().stats()
    }

    pub(crate) fn animation_snapshot_stats(
        &self,
        views: &ViewImageCache,
    ) -> Option<AnimationSnapshotStats> {
        if !self.profile_animations {
            return None;
        }
        let mut snapshots = self.animation_snapshots.borrow_mut();
        snapshots.maintain();
        let mut stats = snapshots.stats();
        let close = views.stats();
        stats.close_created = close.created;
        stats.close_reused = close.reused;
        stats.close_released = close.released;
        stats.live_close_entries = close.live_entries;
        stats.max_live_close_entries = close.max_live_entries;
        Some(stats)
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

/// Serializes the raster tests.
///
/// Each builds its own surfaceless EGL context, and running them concurrently
/// makes GLES readback fail about one run in three. A flaky gate costs far more
/// than the parallelism these two tests give back.
#[cfg(test)]
pub(crate) static RASTER_GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    use super::{BorderPreparationRole, border_preparation_role};

    #[test]
    fn rounded_secondary_border_is_covered_not_failed_when_primary_ring_is_available() {
        assert_eq!(
            border_preparation_role(true, false, true),
            BorderPreparationRole::CoveredByPrimary
        );
        assert_eq!(
            border_preparation_role(true, true, true),
            BorderPreparationRole::PrimaryRing
        );
        assert_eq!(
            border_preparation_role(true, false, false),
            BorderPreparationRole::Ordinary
        );
    }
}
