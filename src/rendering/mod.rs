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
                Element, Id, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                render_elements,
                solid::{SolidColorBuffer, SolidColorRenderElement},
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
                texture::TextureRenderElement,
                utils::{CropRenderElement, RelocateRenderElement, RescaleRenderElement},
            },
            gles::{GlesError, GlesRenderer, GlesTexture},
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
    shell::{
        BorderFill, SceneBlur, SceneBlurAlphaSource, SceneBorder, SceneElement, SceneOpenFade,
        SceneResize, SceneSurface, SceneViewImage,
    },
};

pub(crate) mod animation_shader;
mod animation_snapshot;
pub(crate) use animation_snapshot::RetainedCopyFence;
mod background;
mod blur;
mod capture;
mod closing;
pub(crate) mod color;
mod constant_alpha;
mod cursor_scale;
mod damage;
mod feedback;
#[cfg(test)]
mod framebuffer_effect_contract;
mod geometry;
mod gradient;
pub(crate) use gradient::sample_gradient_segment;
mod opening;
mod optimized_source;
mod primary;
mod projection;
pub(crate) use primary::{PrimaryPlaneScene, TearingCandidate, TearingIntent};
mod representation;
mod resize;
mod rounding;
mod shadow;
mod snapshot;
mod surface_tree;
pub(crate) mod svg;
pub(crate) mod upload;
mod wallpaper;

use animation_snapshot::AnimationSnapshotCache;
pub(crate) use animation_snapshot::AnimationSnapshotStats;
use blur::{AlphaMaskCache, BlurRenderElement, OptimizedBlurCache};
pub(crate) use blur::{
    BlurPass, MAX_EXPANDED_RADIUS, OptimizedBlurStats, render_with_blur_fallback,
};
pub(crate) use capture::{
    CaptureRenderContext, CaptureRenderError, capture_display_frame, finish_capture_readback,
    render_capture,
};
use closing::ClosingRenderCache;
pub(crate) use constant_alpha::surface_tree_constant_alpha_is_opaque;
use cursor_scale::{ScaledXwaylandCursor, scale_for_buffer, scale_shader};
pub(crate) use damage::DisplayMode;
use damage::{FullCommitDamage, requires_full_commit_damage};
pub(crate) use feedback::take_presentation_feedback;
use geometry::{output_holds_cursor, physical_rect_from_rounded_edges};
use opening::OpeningRenderCache;
use resize::{ResizeRenderCache, TransitionRenderOutcome};
use rounding::{
    ExtraDamage, RoundedBorderRenderElement, RoundedColorRenderElement,
    RoundedSurfaceRenderElement, RoundedTextureRenderElement, expanded_radius, fitted_radius,
    shaders, will_clip,
};
use shadow::ShadowRenderElement;
use snapshot::{SnapshotOutputSpace, SnapshotRefresh, SnapshotSurfacePresentation};
use upload::{FillPixel, OverlayUploads};

pub(crate) use snapshot::ViewImageCache;

const CURSOR_OUTLINE_SIZE: (i32, i32) = (14, 20);
const CURSOR_FILL_SIZE: (i32, i32) = (10, 16);
const CURSOR_FILL_OFFSET: (i32, i32) = (2, 2);

render_elements! {
    pub(crate) SceneRenderElement<=GlesRenderer>;
    Background=smithay::backend::renderer::gles::element::PixelShaderElement,
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Blur=BlurRenderElement,
    FrozenTexture=RescaleRenderElement<TextureRenderElement<GlesTexture>>,
    ClippedFrozenTexture=CropRenderElement<RescaleRenderElement<TextureRenderElement<GlesTexture>>>,
    RelocatedBlur=RelocateRenderElement<BlurRenderElement>,
    ClippedSurface=CropRenderElement<color::ColorSurfaceElement>,
    FullDamageClippedSurface=FullCommitDamage<CropRenderElement<color::ColorSurfaceElement>>,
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
    ClippedMemory=CropRenderElement<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Solid=SolidColorRenderElement,
    ClippedFill=CropRenderElement<FillRenderElement>,
    ClippedRoundedSurface=CropRenderElement<RoundedSurfaceRenderElement>,
    FullDamageClippedRoundedSurface=FullCommitDamage<CropRenderElement<RoundedSurfaceRenderElement>>,
    ClippedRoundedSnapshotTexture=CropRenderElement<RoundedTextureRenderElement>,
    AnimationShader=CropRenderElement<smithay::backend::renderer::gles::element::TextureShaderElement>,
    HdrOutput=color::HdrEncodeElement,
    HdrCursor=color::HdrCursorElement,
    Projected=projection::ProjectedRenderElement,
    Preview=smithay::backend::renderer::element::NamespacedElement<projection::ProjectedRenderElement>,
}

render_elements! {
    /// elements one shaped fill prepares, kept apart, a crop can wrap them
    pub(crate) FillRenderElement<=GlesRenderer>;
    RoundedColor=RoundedColorRenderElement,
    RoundedBorder=RoundedBorderRenderElement,
    Shadow=ShadowRenderElement,
    Solid=SolidColorRenderElement,
}

impl From<FillRenderElement> for SceneRenderElement {
    fn from(element: FillRenderElement) -> Self {
        match element {
            FillRenderElement::RoundedColor(element) => element.into(),
            FillRenderElement::RoundedBorder(element) => element.into(),
            FillRenderElement::Shadow(element) => element.into(),
            FillRenderElement::Solid(element) => element.into(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct CursorSnapshot {
    pub(crate) location: Point<f64, Logical>,
    pub(crate) image: CursorImageStatus,
    pub(crate) theme: CursorThemeSnapshot,
    pub(crate) dnd_icon: Option<DndIconSnapshot>,
}

impl CursorSnapshot {
    pub(crate) fn is_absent_on(&self, geometry: Rectangle<i32, Logical>) -> bool {
        self.dnd_icon.is_none()
            && (matches!(self.image, CursorImageStatus::Hidden)
                || !output_holds_cursor(geometry, self.location))
    }
}

#[derive(Clone)]
pub(crate) struct DndIconSnapshot {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<f64, Logical>,
}

/// assembles one output's frame and owns its retained rendering resources
pub(crate) struct OutputSceneRenderer {
    debug_damage: Option<Box<smithay::backend::renderer::damage::OutputDamageTracker>>,
    background: RefCell<background::BackgroundRenderer>,
    fallback: MemoryRenderBuffer,
    outline: SolidColorBuffer,
    fill: SolidColorBuffer,
    closing: RefCell<ClosingRenderCache>,
    fill_pixel: FillPixel,
    overlay_uploads: OverlayUploads,
    optimized_blur: RefCell<OptimizedBlurCache>,
    wallpaper: RefCell<wallpaper::WallpaperCache>,
    alpha_masks: RefCell<AlphaMaskCache>,
    capture_alpha_masks: RefCell<AlphaMaskCache>,
    animation_snapshots: RefCell<AnimationSnapshotCache>,
    opening: RefCell<OpeningRenderCache>,
    resize: RefCell<ResizeRenderCache>,
    closing_failed: Cell<bool>,
    profile_animations: bool,
}

struct PreparedBorder {
    element: FillRenderElement,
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
    needs_ring_shader: bool,
    primary: bool,
    primary_shader_available: bool,
) -> BorderPreparationRole {
    if !needs_ring_shader || !primary_shader_available {
        BorderPreparationRole::Ordinary
    } else if primary {
        BorderPreparationRole::PrimaryRing
    } else {
        BorderPreparationRole::CoveredByPrimary
    }
}

fn opaque_window_ring<'a>(
    surface: &SceneSurface,
    queue: &'a VecDeque<SceneElement>,
    output: SceneOutput<'_>,
) -> Option<&'a SceneBorder> {
    let ring = surface.border_ring.as_ref()?;
    let rounding = surface.rounding?;
    let below_surface = queue.front()?;
    if (surface.protocol_blur.is_some() || matches!(below_surface, SceneElement::Blur(_)))
        && !output.geometry.contains_rect(rounding.geometry)
    {
        return None;
    }
    let next = match below_surface {
        SceneElement::Blur(blur)
            if blur.geometry == rounding.geometry && blur.radius == rounding.radius =>
        {
            queue.get(1)?
        }
        next => next,
    };
    let SceneElement::Border(border) = next else {
        return None;
    };
    (&border.id == ring
        && window_ring_alpha(border, rounding.geometry, rounding.radius, output) == Some(1.0))
    .then_some(border)
}

fn window_shadow<'a>(
    surface: &SceneSurface,
    queue: &'a VecDeque<SceneElement>,
    output: SceneOutput<'_>,
) -> Option<&'a SceneBorder> {
    let rounding = surface.rounding?;
    let owner = surface.image.refreshed()?;
    if surface.border_ring.is_some()
        || !output.geometry.contains_rect(rounding.geometry)
        || surface.clip != Some(rounding.geometry)
    {
        return None;
    }
    let next = match queue.front()? {
        SceneElement::Blur(blur)
            if blur.geometry == rounding.geometry && blur.radius == rounding.radius =>
        {
            queue.get(1)?
        }
        next => next,
    };
    let SceneElement::Border(shadow) = next else {
        return None;
    };
    (matches!(shadow.kind, crate::shell::SceneFillKind::Shadow { .. })
        && shadow.snapshot_owner == Some(owner)
        && shadow.fill.is_solid()
        && shadow.clip.is_none()
        && shadow.content == rounding.geometry
        && shadow.content_radius == rounding.radius)
        .then_some(shadow)
}

fn window_ring_alpha(
    border: &SceneBorder,
    content: Rectangle<i32, Logical>,
    radius: sweets_config::CornerRadius,
    output: SceneOutput<'_>,
) -> Option<f32> {
    let alpha = border.fill.stops().first()?[3];
    if !(border.primary
        && border.kind == crate::shell::SceneFillKind::Ring
        && border.clip.is_none()
        && border.content == content
        && border.content_radius == radius
        && !radius.is_zero()
        && border.outer_radius.is_none()
        && alpha > 0.0
        && border.fill.stops().iter().all(|stop| stop[3] == alpha)
        && (!border.exclusive_output || border.output_name == output.name)
        && border.shape.overlaps(output.geometry))
    {
        return None;
    }
    let inset = Point::from((border.width, border.width));
    if border.shape.loc + inset != border.content.loc
        || border.shape.size.to_point() - inset - inset != border.content.size.to_point()
    {
        return None;
    }
    let outer = physical_rect_from_rounded_edges(border.shape, output.geometry, output.scale);
    let inner = physical_rect_from_rounded_edges(border.content, output.geometry, output.scale);
    let near = inner.loc - outer.loc;
    let far = outer.size.to_point() - near - inner.size.to_point();
    let width = f64::from(border.width) * output.scale;
    let x_deficit = (width - f64::from(near.x.min(far.x))).max(0.0);
    let y_deficit = (width - f64::from(near.y.min(far.y))).max(0.0);
    // Endpoint rounding can bring the two one-pixel ramps together.
    (width - x_deficit.hypot(y_deficit) >= 1.0).then_some(alpha)
}

fn prepare_snapshot_ring(
    renderer: &mut GlesRenderer,
    fill: &FillPixel,
    (content, radius): (crate::layout::LayoutRect, sweets_config::CornerRadius),
    support: &TransitionSupport<'_>,
    texture: &mut RoundedTextureRenderElement,
    output: SceneOutput<'_>,
) -> Option<(smithay::backend::renderer::element::Id, PreparedBorder)> {
    let content = Rectangle::new(content.location.into(), content.size.into());
    if (support.blur.is_some() || !support.protocol_blurs.is_empty())
        && !output.geometry.contains_rect(content)
    {
        return None;
    }
    let (border, alpha) = support.borders.iter().find_map(|border| {
        window_ring_alpha(border, content, radius, output).map(|alpha| (border, alpha))
    })?;
    let prepared = prepare_border_element(renderer, fill, border, output).ok()??;
    let (shape, radius) = prepared.ring?;
    // Screencopy can be drawing the last accepted texture.
    texture
        .pair_with_border(shape, radius, alpha)
        .then(|| (border.id.clone(), prepared))
}

/// prepares one shaped fill
fn prepare_border_element(
    renderer: &mut GlesRenderer,
    fill: &FillPixel,
    border: &SceneBorder,
    output: SceneOutput<'_>,
) -> Result<Option<PreparedBorder>, GlesError> {
    let shape = Rectangle::new(
        (border.shape.loc - output.geometry.loc).to_f64(),
        border.shape.size.to_f64(),
    );
    let content_size = border.content.size.to_f64();
    let radius = fitted_radius(border.content_radius, content_size);
    let outer_radius = border.outer_radius.map_or_else(
        || expanded_radius(radius, border.width as f32, shape.size),
        |radius| fitted_radius(radius, shape.size),
    );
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
        // both radii arrive resolved: the shape's is the owner's outer radius
        // scaled, which no expansion by a width could produce, and the hole's
        // is that outer radius itself
        return prepare_shadow_element(
            renderer,
            fill,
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
    let full_ring =
        border.kind == crate::shell::SceneFillKind::Ring && border.geometry == border.shape;
    if full_ring && border_shader.is_none() {
        return Ok(None);
    }
    // A full ring needs its hole cut out even when its corners are square.
    match border_preparation_role(
        full_ring
            || (border.kind == crate::shell::SceneFillKind::Ring
                && !border.content_radius.is_zero()),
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
            let inner = fill.element(renderer, geometry.loc.to_f64(), border.shape.size)?;
            return Ok(Some(PreparedBorder {
                element: RoundedBorderRenderElement::new(
                    inner,
                    border.id.clone(),
                    border.commit,
                    border.fill.relative_to(output.geometry.loc),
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
    // a gradient needs the shader whatever the corner radius is: the four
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
        let inner = fill.element(renderer, geometry.loc.to_f64(), border.geometry.size)?;
        RoundedColorRenderElement::new(
            inner,
            border.id.clone(),
            border.commit,
            border.fill.relative_to(output.geometry.loc),
            geometry,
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

/// prepares the falloff behind one owner
#[expect(
    clippy::too_many_arguments,
    reason = "one shaped fill needs its buffer, its shape, its falloff and its output"
)]
fn prepare_shadow_element(
    renderer: &mut GlesRenderer,
    fill: &FillPixel,
    border: &SceneBorder,
    output: SceneOutput<'_>,
    shape: Rectangle<f64, Logical>,
    radius: [f32; 4],
    hole: Rectangle<f64, Logical>,
    hole_radius: [f32; 4],
    reach: i32,
    power: u8,
) -> Result<Option<PreparedBorder>, GlesError> {
    let Some(program) = rounding::shadow_shader(renderer) else {
        return Ok(None);
    };
    let geometry = physical_rect_from_rounded_edges(border.geometry, output.geometry, output.scale);
    let inner = fill.element(renderer, geometry.loc.to_f64(), border.geometry.size)?;
    Ok(Some(PreparedBorder {
        element: ShadowRenderElement::new(
            inner,
            border.id.clone(),
            border.commit,
            border.fill.relative_to(output.geometry.loc),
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
        // the snapshot cache stores a shadow's hole where it stores a ring's
        // content, both being an inner shape the fill is not drawn inside
        ring: Some((hole, hole_radius)),
    }))
}

/// draws one shaped fill above whatever a transition has already submitted
fn push_dim_element(
    elements: &mut Vec<SceneRenderElement>,
    renderer: &mut GlesRenderer,
    fill: &FillPixel,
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
    // a failed upload has been logged and simply leaves the dim out
    let Ok(Some(prepared)) = prepare_border_element(renderer, fill, dim, output) else {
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
    elements.push(prepared.element.into());
}

/// a fill as the scene draws it, cropped where its owner is clipped
fn clipped_fill(
    element: FillRenderElement,
    clip: Option<Rectangle<i32, Logical>>,
    output: SceneOutput<'_>,
) -> Option<SceneRenderElement> {
    let Some(clip) = clip else {
        return Some(element.into());
    };
    let clip = clip.intersection(output.geometry)?;
    let crop = physical_rect_from_rounded_edges(clip, output.geometry, output.scale);
    CropRenderElement::from_element(element, output.scale, crop).map(Into::into)
}

/// what a whole-object transition draws beside its own image, and what it
/// draws instead when that image could not be built
struct TransitionSupport<'a> {
    view_id: crate::desktop::ViewId,
    destination: &'a SceneSurface,
    protocol_blurs: &'a [SceneBlur],
    blur: Option<&'a SceneBlur>,
    borders: &'a [SceneBorder],
    shadow: Option<&'a SceneBorder>,
    fallback_blur: Option<&'a SceneBlur>,
    fallback_dim: Option<&'a SceneBorder>,
    fallback_borders: &'a [SceneBorder],
    fallback_shadow: Option<&'a SceneBorder>,
}

impl<'a> TransitionSupport<'a> {
    fn of_open(open: &'a SceneOpenFade) -> Self {
        Self {
            view_id: open.view_id,
            destination: &open.destination,
            protocol_blurs: &open.protocol_blurs,
            blur: open.blur.as_ref(),
            borders: &open.borders,
            shadow: open.shadow.as_ref(),
            fallback_blur: open.fallback_blur.as_ref(),
            fallback_dim: open.fallback_dim.as_ref(),
            fallback_borders: &open.fallback_borders,
            fallback_shadow: open.fallback_shadow.as_ref(),
        }
    }

    fn of_resize(resize: &'a SceneResize) -> Self {
        Self {
            view_id: resize.view_id,
            destination: &resize.destination,
            protocol_blurs: &resize.protocol_blurs,
            blur: resize.blur.as_ref(),
            borders: &resize.borders,
            shadow: resize.shadow.as_ref(),
            fallback_blur: resize.fallback_blur.as_ref(),
            fallback_dim: resize.fallback_dim.as_ref(),
            fallback_borders: &resize.fallback_borders,
            fallback_shadow: resize.fallback_shadow.as_ref(),
        }
    }

    /// queues the support ahead of whatever the scene still holds, so it is
    /// drawn below the image the transition pushed
    fn queue(self, succeeded: bool, queue: &mut VecDeque<SceneElement>) {
        let mut support = if succeeded {
            self.protocol_blurs
                .iter()
                .cloned()
                .map(SceneElement::Blur)
                .chain(self.blur.cloned().map(SceneElement::Blur))
                .chain(self.borders.iter().cloned().map(SceneElement::Border))
                .chain(self.shadow.cloned().map(SceneElement::Border))
                .collect::<Vec<_>>()
        } else {
            let mut destination = self.destination.clone();
            destination.image = SceneViewImage::Refresh(self.view_id.into());
            // the fallback paints the destination surface, so its
            // dim goes above that surface rather than under it
            let mut fallback = self
                .fallback_dim
                .cloned()
                .map(SceneElement::Border)
                .into_iter()
                .collect::<Vec<_>>();
            fallback.push(SceneElement::Surface(destination));
            fallback.extend(self.fallback_blur.cloned().map(SceneElement::Blur));
            fallback.extend(
                self.fallback_borders
                    .iter()
                    .cloned()
                    .map(SceneElement::Border)
                    .chain(self.fallback_shadow.cloned().map(SceneElement::Border)),
            );
            fallback
        };
        while let Some(element) = support.pop() {
            queue.push_front(element);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RenderTarget {
    Display,
    SecureDisplay,
    Capture { include_cursor: bool },
    ViewCapture,
    Projection { display: bool },
}

#[derive(Clone, Copy)]
pub(crate) struct SceneOutput<'a> {
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) name: &'a str,
    pub(crate) scale: f64,
    pub(crate) transform: Transform,
    pub(crate) clear_color: [f32; 4],
    pub(crate) target: RenderTarget,
    /// how converted surfaces are encoded for this render
    pub(crate) color: crate::color::description::ColorTarget,
}

impl RenderTarget {
    fn is_display(self) -> bool {
        matches!(self, Self::Display | Self::SecureDisplay)
    }

    fn is_capture(self) -> bool {
        matches!(
            self,
            Self::Capture { .. } | Self::ViewCapture | Self::Projection { display: false }
        )
    }

    fn includes_cursor(self) -> bool {
        matches!(
            self,
            Self::Display
                | Self::SecureDisplay
                | Self::Capture {
                    include_cursor: true
                }
        )
    }
}

struct ScenePreparation {
    refresh: SnapshotRefresh,
    openings: Vec<(
        crate::desktop::ViewId,
        crate::animation::TransitionGeneration,
        Option<TransitionRenderOutcome>,
    )>,
}

/// whether the opt-in render profile counters are enabled for this session.
pub(crate) fn profile_render() -> bool {
    std::env::var_os("SWEETS_PROFILE_RENDER")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

impl OutputSceneRenderer {
    /// hands pending copy fences to the event loop so idle clients can reuse buffers
    pub(crate) fn take_retained_copy_fences(&self) -> Vec<RetainedCopyFence> {
        self.animation_snapshots
            .borrow_mut()
            .take_retained_copy_fences()
    }

    pub(crate) fn with_background(
        background: &sweets_config::Background,
        artwork: Option<&crate::config::artwork::Artwork>,
    ) -> Self {
        let mut renderer = Self::new();
        renderer.set_background(background);
        renderer.set_background_artwork(artwork);
        renderer
    }

    pub(crate) fn set_background(&mut self, background: &sweets_config::Background) -> bool {
        self.background.get_mut().replace(background)
    }

    pub(crate) fn set_background_artwork(
        &mut self,
        artwork: Option<&crate::config::artwork::Artwork>,
    ) -> bool {
        self.background.get_mut().replace_artwork(artwork)
    }

    pub(crate) fn background_clear_color(&self) -> [f32; 4] {
        self.background.borrow().clear_color()
    }

    pub(crate) fn new() -> Self {
        let profile_animations = profile_render();
        Self {
            debug_damage: None,
            background: Default::default(),
            fallback: fallback_cursor_buffer(),
            outline: SolidColorBuffer::new(CURSOR_OUTLINE_SIZE, Color32F::BLACK),
            fill: SolidColorBuffer::new(CURSOR_FILL_SIZE, [1.0, 1.0, 1.0, 1.0]),
            closing: RefCell::new(ClosingRenderCache::default()),
            fill_pixel: FillPixel::new(),
            overlay_uploads: OverlayUploads::default(),
            optimized_blur: RefCell::new(OptimizedBlurCache::default()),
            wallpaper: Default::default(),
            alpha_masks: RefCell::new(AlphaMaskCache::default()),
            capture_alpha_masks: RefCell::new(AlphaMaskCache::default()),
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
        if output.target.is_capture() {
            self.capture_alpha_masks.borrow_mut().begin_frame();
        }
        let mut preparation = ScenePreparation {
            refresh: SnapshotRefresh::new(output.target.is_display()),
            openings: Vec::new(),
        };
        let elements =
            self.prepare_scene_elements(renderer, views, scene, cursor, output, &mut preparation);
        views.finish_refresh(preparation.refresh, &output.into());
        if output.target.is_capture() {
            self.capture_alpha_masks.borrow_mut().finish_frame();
        }
        elements
    }

    fn prepare_scene_elements(
        &self,
        renderer: &mut GlesRenderer,
        views: &ViewImageCache,
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        output: SceneOutput<'_>,
        preparation: &mut ScenePreparation,
    ) -> Vec<SceneRenderElement> {
        let owns_frame = output.target.is_display();
        if owns_frame {
            views.freeze_retained(renderer, &mut self.animation_snapshots.borrow_mut(), scene);
            self.wallpaper.borrow_mut().retain(scene);
            views.maintain_resize_sources(scene);
            self.alpha_masks.borrow_mut().begin_frame();
            self.opening.borrow_mut().begin_frame(output.name);
            self.closing.borrow_mut().begin_frame(output.name);
            self.resize.borrow_mut().begin_frame(output.name);
            self.prepare_projected_resizes(renderer, views, scene, output);
        }
        let backdrop = self.prepare_optimized_blur(renderer, scene, output);
        let optimized = backdrop
            .as_ref()
            .and_then(|backdrop| backdrop.blur.as_ref());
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
        if !matches!(output.target, RenderTarget::Projection { .. }) {
            self.prepare_scene_openings(renderer, scene, output, preparation);
        }
        // a capture sets no failure flag, so any flag here is the display's
        let animation_batch_failed = preparation.refresh.is_enabled()
            && (self.resize.borrow().has_failed() || self.opening.borrow().has_failed());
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
        let snapshot_space: SnapshotOutputSpace = output.into();
        let mut queue = scene.iter().cloned().collect::<VecDeque<_>>();
        let mut foreground_fill: Option<(Id, usize, PreparedBorder)> = None;
        while let Some(element) = queue.pop_front() {
            let snapshot_refresh = &mut preparation.refresh;
            // transition ownership survives output clipping, including a slide
            // whose curve can bring its frozen image back onto the output.
            match &element {
                SceneElement::Surface(surface) => {
                    if let crate::shell::SceneViewImage::Retain(image) = surface.image {
                        snapshot_refresh.retain(image);
                    }
                }
                SceneElement::Projected(run) => {
                    for image in run.elements.iter().filter_map(|element| match element {
                        SceneElement::Surface(surface) => surface.image.retained(),
                        SceneElement::Resize(resize) => Some(resize.view_id.into()),
                        SceneElement::CloseFade(close) => Some(close.image),
                        _ => None,
                    }) {
                        snapshot_refresh.retain(image);
                    }
                    if owns_frame {
                        for close in run.elements.iter().filter_map(|element| match element {
                            SceneElement::CloseFade(close) => Some(close),
                            _ => None,
                        }) {
                            self.closing.borrow_mut().retain(close);
                        }
                    }
                }
                SceneElement::Resize(resize) => snapshot_refresh.retain(resize.view_id.into()),
                SceneElement::CloseFade(close) => {
                    snapshot_refresh.retain(close.image);
                    if owns_frame {
                        self.closing.borrow_mut().retain(close);
                    }
                }
                _ => {}
            }
            if !element.visible_on_output(output.name, output.geometry) {
                continue;
            }
            match &element {
                SceneElement::Projected(run) => {
                    elements.extend(self.projected_elements(
                        renderer,
                        views,
                        run,
                        cursor,
                        output,
                        preparation,
                    ));
                }
                SceneElement::Blur(effect) => {
                    let mut alpha_masks = if output.target.is_capture() {
                        self.capture_alpha_masks.borrow_mut()
                    } else {
                        self.alpha_masks.borrow_mut()
                    };
                    let retained = effect.alpha_mask.as_ref().and_then(|mask| {
                        matches!(mask.source, SceneBlurAlphaSource::Close { .. })
                            .then(|| views.layer_alpha_mask(mask.image))
                            .flatten()
                    });
                    if let Some(element) = blur::render_element(
                        renderer,
                        effect,
                        output.geometry,
                        output.scale,
                        optimized,
                        Some(&mut alpha_masks),
                        retained.as_ref(),
                    ) {
                        if snapshot_refresh.is_enabled()
                            && let Some(mask) = effect.alpha_mask.as_ref()
                            && matches!(mask.source, SceneBlurAlphaSource::Live { .. })
                            && let Some(retained) = alpha_masks.retained(&effect.id)
                        {
                            snapshot_refresh.cache_layer_alpha_mask(mask.image, retained);
                        }
                        snapshot_refresh.cache_blur(
                            effect.snapshot_owner,
                            effect,
                            &snapshot_space,
                            optimized,
                        );
                        let alpha =
                            foreground_fill.as_ref().map_or(
                                0.0,
                                |(_, _, prepared)| match &prepared.element {
                                    FillRenderElement::RoundedBorder(border) => border.alpha(),
                                    _ => 0.0,
                                },
                            );
                        elements.push(element.behind_border(alpha).into());
                    }
                }
                SceneElement::CloseFade(close) => {
                    let rendered = self.closing.borrow_mut().render(
                        renderer,
                        views,
                        close,
                        output,
                        &self.fill_pixel,
                    );
                    if let Some(rendered) = rendered {
                        elements.extend(rendered);
                        // below the image and below the effects captured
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
                    } else if close.failure_is_fatal && snapshot_refresh.is_enabled() {
                        self.closing_failed.set(true);
                    }
                }
                SceneElement::OpenFade(open) => {
                    let support = TransitionSupport::of_open(open);
                    let outcome = preparation
                        .openings
                        .iter_mut()
                        .find(|(view_id, generation, _)| {
                            *view_id == open.view_id && *generation == open.generation
                        })
                        .and_then(|(_, _, outcome)| outcome.take());
                    if outcome
                        .as_ref()
                        .is_some_and(TransitionRenderOutcome::is_absent)
                    {
                        continue;
                    }
                    let rendered = outcome.and_then(TransitionRenderOutcome::element);
                    let succeeded = rendered.is_some() && !animation_batch_failed;
                    if succeeded {
                        push_dim_element(
                            &mut elements,
                            renderer,
                            &self.fill_pixel,
                            open.dim.as_ref(),
                            output,
                            (&mut *snapshot_refresh, &snapshot_space),
                        );
                    }
                    if succeeded && let Some(mut rendered) = rendered {
                        if let SceneRenderElement::RoundedSnapshotTexture(texture) = &mut rendered {
                            foreground_fill = prepare_snapshot_ring(
                                renderer,
                                &self.fill_pixel,
                                (open.content, open.radius),
                                &support,
                                texture,
                                output,
                            )
                            .map(|(id, ring)| (id, elements.len(), ring));
                        }
                        elements.push(rendered);
                    }
                    support.queue(succeeded, &mut queue);
                }
                SceneElement::Resize(resize) => {
                    let support = TransitionSupport::of_resize(resize);
                    let outcome = prepared_resizes
                        .iter_mut()
                        .find(|(view_id, generation, _)| {
                            *view_id == resize.view_id && *generation == resize.generation
                        })
                        .and_then(|(_, _, outcome)| outcome.take());
                    if outcome
                        .as_ref()
                        .is_some_and(TransitionRenderOutcome::is_absent)
                    {
                        continue;
                    }
                    let rendered = outcome.and_then(TransitionRenderOutcome::element);
                    let succeeded = rendered.is_some() && !animation_batch_failed;
                    if succeeded {
                        push_dim_element(
                            &mut elements,
                            renderer,
                            &self.fill_pixel,
                            resize.dim.as_ref(),
                            output,
                            (&mut *snapshot_refresh, &snapshot_space),
                        );
                    }
                    if succeeded && let Some(mut rendered) = rendered {
                        if let SceneRenderElement::RoundedSnapshotTexture(texture) = &mut rendered {
                            foreground_fill = prepare_snapshot_ring(
                                renderer,
                                &self.fill_pixel,
                                (resize.geometry_content, resize.radius),
                                &support,
                                texture,
                                output,
                            )
                            .map(|(id, ring)| (id, elements.len(), ring));
                        }
                        elements.push(rendered);
                    }
                    support.queue(succeeded, &mut queue);
                }
                SceneElement::Border(border) | SceneElement::Wallpaper(border) => {
                    if matches!(element, SceneElement::Wallpaper(_))
                        && let Some(source) = backdrop.as_ref().map(|backdrop| &backdrop.source)
                        && let Some(wallpaper) =
                            self.wallpaper_element(renderer, border, source, output)
                    {
                        elements.push(wallpaper);
                        continue;
                    }
                    let (insert_at, prepared) =
                        match foreground_fill.take_if(|(id, _, _)| id == &border.id) {
                            Some((_, index, prepared)) => (Some(index), Some(prepared)),
                            None => (
                                None,
                                prepare_border_element(renderer, &self.fill_pixel, border, output)
                                    .ok()
                                    .flatten(),
                            ),
                        };
                    if let Some(prepared) = prepared {
                        snapshot_refresh.cache_border(
                            border.snapshot_owner,
                            border.clone(),
                            &snapshot_space,
                            prepared.geometry,
                            prepared.shape,
                            prepared.outer_radius,
                            prepared.ring,
                        );
                        if let Some(index) = insert_at {
                            elements.insert(index, prepared.element.into());
                        } else {
                            elements.extend(clipped_fill(prepared.element, border.clip, output));
                        }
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
                SceneElement::Text(text) => {
                    let Some(clip) = text.clip.intersection(output.geometry) else {
                        continue;
                    };
                    let location: Point<i32, Physical> = (text.location - output.geometry.loc)
                        .to_physical_precise_round(output.scale);
                    if let Some(element) =
                        text.upload
                            .text_element(renderer, location.to_f64(), text, output.name)
                    {
                        let crop =
                            physical_rect_from_rounded_edges(clip, output.geometry, output.scale);
                        if let Some(element) =
                            CropRenderElement::from_element(element, output.scale, crop)
                        {
                            elements.push(element.into());
                        }
                    }
                }
                SceneElement::Memory(memory) => {
                    let location: Point<i32, Physical> = (memory.location - output.geometry.loc)
                        .to_physical_precise_round(output.scale);
                    if let Some(element) = self.overlay_uploads.element(
                        renderer,
                        location.to_f64(),
                        memory,
                        output.name,
                    ) {
                        elements.push(element.into());
                    }
                }
                SceneElement::Surface(surface) => {
                    foreground_fill = None;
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
                        optimized,
                        output.color,
                    );
                    // a view this frame is not a usable image of still keeps
                    // the one it has; see [`SceneViewImage::Retain`]
                    if let Some(retained) = surface.image.retained() {
                        snapshot_refresh.retain(retained);
                    }
                    snapshot_refresh.cache_surface(
                        // only the visual owner publishes this renderer's image;
                        // a neighbouring output draws the spill at its own scale
                        surface
                            .image
                            .refreshed()
                            .filter(|_| surface.output_name == output.name),
                        renderer,
                        // the cache redraws a client texture unconverted, so a
                        // described surface stays out of it
                        surface_nodes
                            .iter()
                            .filter(|node| !node.surface.is_converted())
                            .map(|node| {
                                (
                                    node.surface.inner(),
                                    node.physical_location,
                                    (matches!(surface.image, SceneViewImage::Contribute(_))
                                        && node.blur.is_some())
                                    .then_some(node.blur_source.as_ref())
                                    .flatten(),
                                    node.snapshot_alpha,
                                )
                            }),
                        &snapshot_space,
                        optimized,
                        SnapshotSurfacePresentation {
                            // transition can bring offscreen pixels back into
                            // view. The display boundary is not part of its source
                            clip: surface.clip.map_or(local_clip, |clip| {
                                physical_rect_from_rounded_edges(
                                    clip,
                                    output.geometry,
                                    output.scale,
                                )
                            }),
                            content: surface
                                .clip
                                .filter(|_| !matches!(surface.image, SceneViewImage::Contribute(_)))
                                .map(|content| {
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
                    let (surface_shader, color_shader, border_shader) = if rounding.is_some() {
                        shaders(renderer)
                    } else {
                        (None, None, None)
                    };
                    let has_texture_conversion = rounding.is_some()
                        && surface_nodes
                            .iter()
                            .any(|node| node.surface.has_texture_conversion());
                    let converted_shader = if has_texture_conversion {
                        color::ConvertPrograms::get(renderer).map(|programs| programs.rounded)
                    } else {
                        None
                    };
                    // The opaque ring supplies the only antialiasing at the shared edge.
                    foreground_fill = opaque_window_ring(surface, &queue, output)
                        .filter(|_| {
                            surface_shader.is_some()
                                && color_shader.is_some()
                                && border_shader.is_some()
                                && (!has_texture_conversion || converted_shader.is_some())
                        })
                        .and_then(|border| {
                            let prepared =
                                prepare_border_element(renderer, &self.fill_pixel, border, output)
                                    .ok()??;
                            Some((border.id.clone(), elements.len(), prepared))
                        });
                    let behind_opaque_border = foreground_fill.is_some();
                    let mut shadow_edge = None;
                    if let [node] = surface_nodes.as_slice()
                        && surface_shader.is_some()
                        && (!has_texture_conversion || converted_shader.is_some())
                        && matches!(node.surface.inner().texture(), smithay::backend::renderer::element::surface::WaylandSurfaceTexture::Texture(_))
                        && node.surface.geometry(output.scale.into()).contains_rect(local_clip)
                        && let Some((shape, radius)) = rounding
                        && will_clip(&node.surface, output.scale, shape, radius)
                        && let Some(shadow) = window_shadow(surface, &queue, output)
                        && let Ok(Some(prepared)) =
                            prepare_border_element(renderer, &self.fill_pixel, shadow, output)
                        && let FillRenderElement::Shadow(element) = &prepared.element
                        && let Some(edge) = element.solid_edge()
                    {
                        // Reserve the exterior shadow before any of this window's blur can cover it.
                        shadow_edge = Some(edge);
                        foreground_fill = Some((shadow.id.clone(), elements.len() + 1, prepared));
                    }
                    for node in surface_nodes {
                        let element = node.surface;
                        let rendered = (|| {
                            // a rounded element is cropped only when it reaches past the clip,
                            // which a workspace slide makes happen
                            let contained =
                                local_clip.contains_rect(element.geometry(output.scale.into()));
                            if let Some((shape, radius)) = rounding
                                && will_clip(&element, output.scale, shape, radius)
                            {
                                match element.inner().texture() {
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
                                        converted_shader.clone(),
                                    )
                                    .behind_opaque_border(behind_opaque_border)
                                    .with_shadow_edge(shadow_edge.take());
                                    if contained {
                                        return Some(if full_commit_damage {
                                            FullCommitDamage::new(rounded).into()
                                        } else {
                                            rounded.into()
                                        });
                                    }
                                    let rounded = CropRenderElement::from_element(
                                        rounded,
                                        output.scale,
                                        local_clip,
                                    )?;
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
                                    // a failed upload degrades to the unrounded
                                    // colour below, as a missing shader does,
                                    // rather than dropping the client's surface
                                    if let Ok(inner) = self.fill_pixel.element(
                                        renderer,
                                        geometry.loc.to_f64(),
                                        element.inner().view().dst,
                                    ) {
                                        let shader = color_shader.clone().unwrap_or_else(|| {
                                            unreachable!("the arm is guarded on the color shader")
                                        });
                                        let color = element.converted_solid_color().unwrap_or(*color);
                                        let rounded = RoundedColorRenderElement::new(
                                            inner,
                                            element.id().clone(),
                                            element.current_commit(),
                                            BorderFill::solid(color * element.alpha()),
                                            geometry,
                                            shape,
                                            radius,
                                            output.scale,
                                            shader,
                                        ).behind_opaque_border(behind_opaque_border);
                                        if contained {
                                            return Some(rounded.into());
                                        }
                                        return CropRenderElement::from_element(
                                            FillRenderElement::RoundedColor(rounded),
                                            output.scale,
                                            local_clip,
                                        )
                                        .map(Into::into);
                                    }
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
                            elements.push(
                                effect
                                    .behind_border(f32::from(u8::from(behind_opaque_border)))
                                    .into(),
                            );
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
                // the scene resolves every request into a dimmer before it is
                // rendered, so one left over has no identity to damage with
                SceneElement::DimAround(_) => {}
            }
        }
        if owns_frame {
            if animation_batch_failed {
                // the ready surfaces won this frame, including on an undamaged submission
                self.opening.borrow_mut().discard_pending(output.name);
                self.resize.borrow_mut().discard_pending(output.name);
            }
            self.alpha_masks.borrow_mut().finish_frame();
            self.opening
                .borrow_mut()
                .finish_frame(&mut self.animation_snapshots.borrow_mut(), output.name);
            self.closing.borrow_mut().finish_frame(output.name);
            self.resize
                .borrow_mut()
                .finish_frame(&mut self.animation_snapshots.borrow_mut(), output.name);
        }
        if matches!(
            output.target,
            RenderTarget::Display | RenderTarget::Capture { .. }
        ) {
            let mut background = self.background.borrow_mut();
            if let Some(artwork) =
                background.prepare_artwork(renderer, output.geometry.size, output.scale)
            {
                elements.push(artwork.into());
            }
            if let Some(paint) = background.prepare(renderer, output.geometry.size, output.scale) {
                elements.push(paint.into());
            }
        }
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
        self.wallpaper.borrow_mut().release();
        self.optimized_blur.borrow_mut().release();
        self.alpha_masks.borrow_mut().release();
        self.capture_alpha_masks.borrow_mut().release();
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

impl OutputSceneRenderer {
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
        let location: Point<i32, Physical> =
            (icon.location - output_geometry.loc.to_f64()).to_physical_precise_round(output_scale);
        render_elements_from_surface_tree::<
            GlesRenderer,
            WaylandSurfaceRenderElement<GlesRenderer>,
        >(
            renderer,
            &icon.surface,
            location,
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
        if !output_holds_cursor(output_geometry, cursor.location) {
            return Vec::new();
        }

        let local = cursor.location - output_geometry.loc.to_f64();
        match &cursor.image {
            CursorImageStatus::Hidden => Vec::new(),
            CursorImageStatus::Surface(surface) if surface.alive() => {
                let hotspot = cursor_surface_hotspot(surface);
                let location: Point<i32, Physical> =
                    (local - hotspot.to_f64()).to_physical_precise_round(output_scale);
                let elements = render_elements_from_surface_tree::<
                    GlesRenderer,
                    WaylandSurfaceRenderElement<GlesRenderer>,
                >(
                    renderer, surface, location, output_scale, 1.0, Kind::Cursor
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
                    let physical_location: Point<i32, Physical> =
                        (local - frame.hotspot).to_physical_precise_round(output_scale);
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
                .unwrap_or_else(|| self.fallback_elements(renderer, local, output_scale)),
            CursorImageStatus::Surface(_) => self.fallback_elements(renderer, local, output_scale),
        }
    }

    fn fallback_elements(
        &self,
        renderer: &mut GlesRenderer,
        location: Point<f64, Logical>,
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
        // the fill sits inside the outline, so its offset is a fixed physical
        // delta from the placed outline rather than a second rounding of the
        // pointer: rounding both would let the two drift a pixel apart as the
        // cursor moves
        let fill_offset: Point<i32, Physical> = Point::<i32, Logical>::from(CURSOR_FILL_OFFSET)
            .to_f64()
            .to_physical_precise_round(output_scale);
        vec![
            SolidColorRenderElement::from_buffer(
                &self.fill,
                physical_location + fill_offset,
                output_scale,
                1.0,
                Kind::Cursor,
            )
            .into(),
            SolidColorRenderElement::from_buffer(
                &self.outline,
                physical_location,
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

/// serializes the raster tests
#[cfg(test)]
pub(crate) static RASTER_GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// a headless GLES renderer for the raster tests, or `None` where EGL has no
/// surfaceless device. Callers hold [`RASTER_GPU`] for the duration.
#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "Smithay EGL construction requires an audited unsafe call"
)]
pub(crate) fn surfaceless_renderer() -> Option<smithay::backend::renderer::gles::GlesRenderer> {
    use smithay::backend::egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay};

    unsafe {
        let display = EGLDisplay::new(EGLSurfacelessDisplay).ok()?;
        let context = EGLContext::new(&display).ok()?;
        smithay::backend::renderer::gles::GlesRenderer::new(context).ok()
    }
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

    #[test]
    fn gradient_border_strips_keep_shared_physical_endpoints() {
        use super::{
            BorderFill, FillPixel, RenderTarget, SceneBorder, SceneOutput, prepare_border_element,
        };
        use crate::shell::SceneFillKind;
        use smithay::{
            backend::renderer::{
                element::{Element, Id},
                utils::CommitCounter,
            },
            utils::{Logical, Rectangle, Transform},
        };

        let _gpu = super::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = super::surfaceless_renderer() else {
            eprintln!("EGL surfaceless unavailable; gradient border geometry skipped");
            return;
        };
        let config = sweets_config::load_source(
            std::path::Path::new("/test/border.lua"),
            br##"sweets.border({ focused = { "#C27AFF", "#7AA2F7", angle = 45 } })"##,
        )
        .expect("gradient configuration");
        let pixel = FillPixel::new();
        for scale in [1.0, 1.5, 2.0] {
            for x in [30, 31] {
                for width in [100, 101] {
                    let shape = Rectangle::<i32, Logical>::new((x, 8).into(), (width, 80).into());
                    let content = Rectangle::new((x + 4, 12).into(), (width - 8, 72).into());
                    let output = SceneOutput {
                        geometry: Rectangle::from_size((200, 100).into()),
                        name: "border-test",
                        scale,
                        transform: Transform::Normal,
                        clear_color: [0.0; 4],
                        target: RenderTarget::Display,
                        color: crate::color::description::ColorTarget::Sdr,
                    };
                    for (index, geometry) in [
                        Rectangle::new(shape.loc, (width, 4).into()),
                        Rectangle::new((x + width - 4, 12).into(), (4, 72).into()),
                        Rectangle::new((x, 84).into(), (width, 4).into()),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let border = SceneBorder {
                            id: Id::new(),
                            commit: CommitCounter::default(),
                            kind: SceneFillKind::Ring,
                            fill: BorderFill::from_config(config.border().focused()),
                            geometry,
                            shape,
                            content,
                            content_radius: Default::default(),
                            outer_radius: None,
                            width: 4,
                            primary: index == 0,
                            output_name: output.name.into(),
                            exclusive_output: false,
                            snapshot_owner: None,
                            special: false,
                            clip: None,
                        };
                        let prepared =
                            prepare_border_element(&mut renderer, &pixel, &border, output)
                                .expect("border upload")
                                .expect("gradient strip");
                        assert_eq!(
                            prepared.element.geometry(scale.into()),
                            prepared.geometry,
                            "scale={scale} x={x} width={width} strip={index}"
                        );
                    }
                }
            }
        }
        eprintln!("gradient border geometry executed across integer and fractional phases");
    }

    #[test]
    fn shrunken_rings_and_shadows_look_the_same_however_damage_splits_them() {
        use super::{
            BorderFill, FillPixel, RenderTarget, SceneBorder, SceneOutput, prepare_border_element,
        };
        use crate::shell::SceneFillKind;
        use smithay::{
            backend::{
                allocator::Fourcc,
                renderer::{
                    Bind, Color32F, ExportMem, Frame, Offscreen, Renderer,
                    element::{
                        Element, Id, RenderElement,
                        utils::{
                            CropRenderElement, Relocate, RelocateRenderElement,
                            RescaleRenderElement,
                        },
                    },
                    gles::GlesTexture,
                    utils::CommitCounter,
                },
            },
            utils::{Logical, Physical, Rectangle, Size, Transform},
        };

        let _gpu = super::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = super::surfaceless_renderer() else {
            eprintln!("EGL surfaceless unavailable; shrunken ring raster lab skipped");
            return;
        };
        let pixel = FillPixel::new();
        let output = SceneOutput {
            geometry: Rectangle::from_size((1920, 1080).into()),
            name: "overview-test",
            scale: 1.0,
            transform: Transform::Normal,
            clear_color: [0.0; 4],
            target: RenderTarget::Display,
            color: crate::color::description::ColorTarget::Sdr,
        };
        // the lower tile of a 1920x1080 scrolling overview, cut by the edge of the screen
        let (tile, size) = ((480, 842), Size::<i32, Physical>::from((1920, 1080)));
        let clip = Rectangle::new(tile.into(), (960, 238).into());
        // at half size these odd widths put the edge of the hole on the centre of a pixel
        for (kind, width, reach, contested_row) in [
            (SceneFillKind::Ring, 9, 0, 850),
            (
                SceneFillKind::Shadow {
                    reach: 15,
                    power: 1,
                    radius: sweets_config::CornerRadius::uniform(30),
                },
                0,
                15,
                845,
            ),
        ] {
            let grown = |by: i32| {
                Rectangle::<i32, Logical>::new(
                    (8 - by, 8 - by).into(),
                    (948 + 2 * by, 1064 + 2 * by).into(),
                )
            };
            let border = SceneBorder {
                id: Id::new(),
                commit: CommitCounter::default(),
                kind,
                fill: BorderFill::from_config(Default::default()),
                geometry: grown(reach),
                shape: grown(0),
                content: grown(-width),
                content_radius: sweets_config::CornerRadius::uniform(21),
                outer_radius: None,
                width,
                primary: true,
                output_name: output.name.into(),
                exclusive_output: false,
                snapshot_owner: None,
                special: false,
                clip: None,
            };
            let element = prepare_border_element(&mut renderer, &pixel, &border, output)
                .expect("fill upload")
                .expect("shaped fill")
                .element;
            let element = RescaleRenderElement::from_element(element, (0, 0).into(), 0.5);
            let element = RelocateRenderElement::from_element(element, tile, Relocate::Relative);
            let element =
                CropRenderElement::from_element(element, 1.0, clip).expect("visible part");
            let dst = element.geometry(1.0.into());
            let mut draw = |strip: i32| {
                let damage = (0..dst.size.w)
                    .step_by(strip as usize)
                    .map(|x| {
                        Rectangle::new(
                            (x, 0).into(),
                            (strip.min(dst.size.w - x), dst.size.h).into(),
                        )
                    })
                    .collect::<Vec<_>>();
                let mut texture = Offscreen::<GlesTexture>::create_buffer(
                    &mut renderer,
                    Fourcc::Abgr8888,
                    (1920, 1080).into(),
                )
                .expect("target");
                let mut target = renderer.bind(&mut texture).expect("bound target");
                let mut frame = renderer
                    .render(&mut target, size, Transform::Normal)
                    .expect("frame");
                frame
                    .clear(Color32F::TRANSPARENT, &[Rectangle::from_size(size)])
                    .expect("clear");
                element
                    .draw(&mut frame, element.src(), dst, &damage, &[], None)
                    .expect("draw");
                frame.finish().expect("finish").wait().expect("sync");
                drop(target);
                let mapping = renderer
                    .copy_texture(
                        &texture,
                        Rectangle::from_size((1920, 1080).into()),
                        Fourcc::Abgr8888,
                    )
                    .expect("download");
                renderer.map_texture(&mapping).expect("mapping").to_vec()
            };
            let whole = draw(dst.size.w);
            // the window below starts on the next row, so nothing else covers this one
            assert!(
                whole[(contested_row * 1920 + 700) * 4 + 3] > 0,
                "{kind:?} leaves a gap beside the window"
            );
            for strip in [1, 7, 64, 229] {
                let changed = whole
                    .iter()
                    .zip(draw(strip))
                    .filter(|(whole, split)| whole.abs_diff(*split) > 1)
                    .count();
                assert_eq!(changed, 0, "{kind:?} drawn in strips of {strip}");
            }
        }
    }
}
