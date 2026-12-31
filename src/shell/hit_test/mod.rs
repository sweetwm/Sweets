use std::sync::Arc;

use smithay::{
    backend::renderer::{
        element::memory::MemoryRenderBuffer,
        element::{Id, solid::SolidColorBuffer},
        utils::CommitCounter,
    },
    desktop::{PopupKind, PopupManager, WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
};

use super::{
    ShellState,
    appearance::{
        PresentedAppearance,
        border::BorderFill,
        effect::{backdrop_blur_alpha, popup_blur_element},
        visual::ViewBlurParameters,
    },
    layer::root_surface,
    popup::effective_geometry,
};
use crate::{
    capture::ScenePurpose,
    desktop::{ResizeEdge, ViewId},
    layout::LayoutRect,
};

mod border_resize;
mod output;
pub(crate) use border_resize::resize_edge_at;
pub(crate) use output::SurfaceOutputAssignment;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SurfaceDamagePolicy {
    #[default]
    Tracked,
    FullOnFractionalScale,
}

/// what this frame does for the renderer's cached image of a view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SceneViewImage {
    #[default]
    Unrelated,
    Refresh(super::ImageId),
    /// Adds descendant pixels and backdrops without replacing the owner's content anchor.
    Contribute(super::ImageId),
    Retain(super::ImageId),
}

impl SceneViewImage {
    /// the view whose image this frame replaces, if any
    pub(crate) const fn refreshed(self) -> Option<super::ImageId> {
        match self {
            Self::Refresh(image) | Self::Contribute(image) => Some(image),
            Self::Unrelated | Self::Retain(_) => None,
        }
    }

    /// the view whose image must survive this frame, however it was produced
    pub(crate) const fn retained(self) -> Option<super::ImageId> {
        match self {
            Self::Refresh(image) | Self::Contribute(image) | Self::Retain(image) => Some(image),
            Self::Unrelated => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct SceneSurface {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
    pub(crate) visibility: Option<Rectangle<i32, Logical>>,
    pub(crate) output_name: String,
    pub(crate) image: SceneViewImage,
    pub(crate) damage_policy: SurfaceDamagePolicy,
    pub(crate) rounding: Option<SceneRounding>,
    pub(crate) border_ring: Option<Id>,
    pub(crate) opacity: f32,
    /// source appearance before a compositor-only reveal
    pub(crate) snapshot_opacity: Option<f32>,
    pub(crate) protocol_blur: Option<SceneProtocolBlur>,
    pub(crate) optimized_blur_source: bool,
    pub(crate) exclusive_output: bool,
    pub(crate) special: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SceneProtocolBlur {
    pub(crate) snapshot_alpha: Option<f32>,
    pub(crate) mode: sweets_config::BlurMode,
    pub(crate) strength: sweets_config::BlurStrength,
    pub(crate) finish: sweets_config::BlurFinish,
    pub(crate) alpha: f32,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) visual_epoch: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SceneRounding {
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) radius: sweets_config::CornerRadius,
}

#[derive(Clone)]
pub(crate) struct SceneBlur {
    pub(crate) snapshot_alpha: Option<f32>,
    pub(crate) snapshot_owner: Option<super::ImageId>,
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) regions: Option<Arc<Vec<Rectangle<i32, Logical>>>>,
    pub(crate) clip: Option<SceneRounding>,
    pub(crate) mode: sweets_config::BlurMode,
    pub(crate) strength: sweets_config::BlurStrength,
    pub(crate) finish: sweets_config::BlurFinish,
    pub(crate) alpha: f32,
    pub(crate) alpha_mask: Option<SceneBlurAlphaMask>,
    pub(crate) output_name: String,
    pub(crate) exclusive_output: bool,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) struct SceneBlurAlphaMask {
    pub(crate) image: super::ImageId,
    pub(crate) source: SceneBlurAlphaSource,
    pub(crate) threshold: sweets_config::BlurIgnoreAlpha,
}

#[derive(Clone)]
pub(crate) enum SceneBlurAlphaSource {
    Live {
        surface: WlSurface,
        location: Point<i32, Logical>,
    },
    Close {
        from: LayoutRect,
        to: LayoutRect,
    },
}

pub(crate) struct SpecialBlurVisual {
    id: Id,
    commit: CommitCounter,
    last: Option<SpecialBlurParameters>,
}

impl Default for SpecialBlurVisual {
    fn default() -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            last: None,
        }
    }
}

#[derive(Eq, PartialEq)]
struct SpecialBlurParameters {
    output_name: String,
    bounds: LayoutRect,
    strength: sweets_config::BlurStrength,
    finish: sweets_config::BlurFinish,
    alpha_bits: u32,
}

impl SceneSurface {
    /// false once Overview projects the surface out of view
    pub(crate) fn has_visible_area(&self) -> bool {
        self.visibility
            .is_none_or(|bounds| bounds.size.w > 0 && bounds.size.h > 0)
    }

    pub(crate) fn visible_on_output(
        &self,
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        if self.exclusive_output && self.output_name != output_name {
            return false;
        }
        let visible = match (self.visibility, self.clip) {
            (Some(geometry), Some(clip)) => geometry.intersection(clip),
            (None, None) => return self.output_name == output_name,
            (geometry, clip) => geometry.or(clip),
        };
        visible.is_some_and(|geometry| {
            geometry.size.w > 0 && geometry.size.h > 0 && geometry.overlaps(output_geometry)
        })
    }

    /// whether both are the same surface drawn at the same place
    pub(crate) fn same_place(&self, other: &Self) -> bool {
        self.surface == other.surface
            && self.location == other.location
            && self.clip == other.clip
            && self.visibility == other.visibility
            && self.output_name == other.output_name
            && self.exclusive_output == other.exclusive_output
    }

    pub(crate) fn has_protocol_blur(&self) -> bool {
        self.protocol_blur.is_some() && crate::protocol::surface_tree_has_blur(&self.surface)
    }
}

/// which outputs one resize transition belongs to while it runs
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResizeOutputOwnership {
    /// the output this transition started on, fixed for its whole run.
    source: String,
    pacing_destination: bool,
    outputs: super::transition::motion::MotionOutputs,
}

impl ResizeOutputOwnership {
    /// a resize that may be drawn only on the output it started on
    pub(crate) fn confined(source: String) -> Self {
        Self {
            pacing_destination: false,
            source,
            outputs: super::transition::motion::MotionOutputs::Confined,
        }
    }

    pub(super) fn of_motion(motion: &super::transition::motion::GeometryMotion) -> Self {
        Self {
            source: motion.output_name().to_owned(),
            pacing_destination: motion.pacing_output() != motion.output_name(),
            outputs: motion.outputs().clone(),
        }
    }

    pub(crate) fn paced_by(&self, output_name: &str) -> bool {
        let pacing = if self.pacing_destination {
            self.outputs.crossing_to().unwrap_or(&self.source)
        } else {
            &self.source
        };
        pacing == output_name
    }

    /// true while this resize may only be drawn on the output it started on
    pub(crate) const fn is_confined(&self) -> bool {
        self.outputs.is_confined()
    }

    fn visible_on(
        &self,
        drawn: Rectangle<i32, Logical>,
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        if self.is_confined() {
            return self.source == output_name && drawn.overlaps(output_geometry);
        }
        self.source == output_name
            || self.outputs.crossing_to() == Some(output_name)
            || drawn.overlaps(output_geometry)
    }
}

/// what one shaped fill covers
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SceneFillKind {
    Ring,
    Whole,
    Shadow {
        reach: i32,
        power: u8,
        radius: sweets_config::CornerRadius,
    },
}

impl SceneFillKind {
    pub(crate) const fn covers_content(self) -> bool {
        matches!(self, Self::Whole)
    }
}

#[derive(Clone)]
pub(crate) struct SceneBorder {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) kind: SceneFillKind,
    pub(crate) fill: BorderFill,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) shape: Rectangle<i32, Logical>,
    pub(crate) content: Rectangle<i32, Logical>,
    pub(crate) content_radius: sweets_config::CornerRadius,
    /// none expands the content corners by width; Some fixes the outer corners
    pub(crate) outer_radius: Option<sweets_config::CornerRadius>,
    pub(crate) width: i32,
    pub(crate) primary: bool,
    pub(crate) output_name: String,
    pub(crate) exclusive_output: bool,
    pub(crate) snapshot_owner: Option<super::ImageId>,
    pub(crate) special: bool,
    /// crops the fill, for an owner a workspace slide has part way off its output
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
}

#[derive(Clone)]
pub(crate) struct SceneDamage {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) output_name: String,
    pub(crate) exclusive_output: bool,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) struct SceneSolid {
    pub(crate) buffer: SolidColorBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) output_name: String,
}

/// which compositor overlay a [`SceneMemory`] raster is
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SceneOverlay {
    ConfigError,
    ModeIndicator,
    QuitNotice,
    LockNotice,
    Switcher,
    Bindings,
}

#[derive(Clone)]
pub(crate) struct SceneMemory {
    pub(crate) overlay: SceneOverlay,
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) output_name: String,
    pub(crate) alpha: f32,
}

#[derive(Clone)]
pub(crate) struct SceneCloseFade {
    pub(crate) image: super::ImageId,
    pub(crate) generation: crate::animation::TransitionGeneration,
    pub(crate) output_name: String,
    pub(crate) outer: LayoutRect,
    pub(crate) geometry_outer: LayoutRect,
    pub(crate) alpha: f32,
    pub(crate) effect: sweets_config::WindowAnimationType,
    pub(crate) effects: Vec<SceneBlur>,
    pub(crate) shadow: Option<SceneBorder>,
    pub(crate) shadow_bounds: Option<Rectangle<i32, Logical>>,
    pub(crate) special: bool,
    pub(crate) failure_is_fatal: bool,
}

#[derive(Clone)]
pub(crate) struct SceneResize {
    pub(crate) view_id: crate::desktop::ViewId,
    pub(crate) generation: crate::animation::TransitionGeneration,
    pub(crate) source_outer: LayoutRect,
    pub(crate) source_content: LayoutRect,
    pub(crate) target_outer: LayoutRect,
    pub(crate) target_content: LayoutRect,
    pub(crate) geometry_outer: LayoutRect,
    pub(crate) geometry_content: LayoutRect,
    pub(crate) crop_content: LayoutRect,
    pub(crate) opacity: f32,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) frozen_content: super::transition::resize::FrozenResizeContent,
    pub(crate) outputs: ResizeOutputOwnership,
    pub(crate) destination: SceneSurface,
    pub(crate) content_revision: u64,
    pub(crate) protocol_blurs: Vec<SceneBlur>,
    pub(crate) blur: Option<SceneBlur>,
    pub(crate) fallback_blur: Option<SceneBlur>,
    pub(crate) dim: Option<SceneBorder>,
    pub(crate) fallback_dim: Option<SceneBorder>,
    pub(crate) borders: Vec<SceneBorder>,
    pub(crate) fallback_borders: Vec<SceneBorder>,
    pub(crate) shadow: Option<SceneBorder>,
    pub(crate) fallback_shadow: Option<SceneBorder>,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) struct SceneOpenFade {
    pub(crate) view_id: crate::desktop::ViewId,
    pub(crate) generation: crate::animation::TransitionGeneration,
    pub(crate) outer: LayoutRect,
    pub(crate) content: LayoutRect,
    pub(crate) geometry_outer: LayoutRect,
    pub(crate) opacity: f32,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) fade: f32,
    pub(crate) effect: sweets_config::WindowAnimationType,
    pub(crate) destination: SceneSurface,
    pub(crate) content_revision: u64,
    pub(crate) visual_epoch: u64,
    pub(crate) protocol_blurs: Vec<SceneBlur>,
    pub(crate) blur: Option<SceneBlur>,
    pub(crate) fallback_blur: Option<SceneBlur>,
    pub(crate) dim: Option<SceneBorder>,
    pub(crate) fallback_dim: Option<SceneBorder>,
    pub(crate) borders: Vec<SceneBorder>,
    pub(crate) fallback_borders: Vec<SceneBorder>,
    pub(crate) shadow: Option<SceneBorder>,
    pub(crate) fallback_shadow: Option<SceneBorder>,
    pub(crate) special: bool,
    /// crops the transformed object, for a special overlay sliding across its output
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
}

#[derive(Clone)]
pub(crate) enum SceneElement {
    Surface(SceneSurface),
    Projected(Box<crate::shell::SceneProjectedRun>),
    Blur(SceneBlur),
    Border(SceneBorder),
    Wallpaper(SceneBorder),
    Solid(SceneSolid),
    Memory(SceneMemory),
    Text(super::text::SceneText),
    CloseFade(Box<SceneCloseFade>),
    OpenFade(Box<SceneOpenFade>),
    Resize(Box<SceneResize>),
    Damage(SceneDamage),
    /// resolved into one dimmer per output before the renderer sees the scene
    DimAround(super::SceneDimAround),
}

impl SceneElement {
    pub(crate) fn output_name(&self) -> &str {
        match self {
            Self::Surface(surface) => &surface.output_name,
            Self::Projected(run) => &run.output_name,
            Self::Blur(blur) => &blur.output_name,
            Self::Border(border) | Self::Wallpaper(border) => &border.output_name,
            Self::Solid(solid) => &solid.output_name,
            Self::Memory(memory) => &memory.output_name,
            Self::Text(text) => &text.output_name,
            Self::CloseFade(close) => &close.output_name,
            Self::OpenFade(open) => &open.destination.output_name,
            Self::Resize(resize) => &resize.destination.output_name,
            Self::Damage(damage) => &damage.output_name,
            Self::DimAround(dim) => dim.output_name(),
        }
    }

    pub(crate) fn visible_on_output(
        &self,
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        match self {
            Self::Surface(surface) => surface.visible_on_output(output_name, output_geometry),
            Self::Projected(run) => run.visible_on_output(output_name, output_geometry),
            Self::Blur(blur) => {
                (!blur.exclusive_output || blur.output_name == output_name)
                    && blur.geometry.overlaps(output_geometry)
            }
            Self::Border(border) | Self::Wallpaper(border) => {
                if border.exclusive_output && border.output_name != output_name {
                    return false;
                }
                let geometry = if border.kind == SceneFillKind::Ring
                    && border.primary
                    && !border.content_radius.is_zero()
                {
                    border.shape
                } else {
                    border.geometry
                };
                geometry.overlaps(output_geometry)
            }
            Self::Solid(solid) => solid.output_name == output_name,
            Self::Memory(memory) => memory.output_name == output_name,
            Self::Text(text) => {
                text.output_name == output_name && text.clip.overlaps(output_geometry)
            }
            // Descendant pixels can remain visible after the root leaves the output.
            Self::CloseFade(close) if matches!(close.image, super::ImageId::Layer(_)) => {
                close.output_name == output_name
            }
            Self::CloseFade(close) => output_owned_animation_visible(
                &close.output_name,
                output_name,
                close.geometry_outer,
                close.shadow_bounds,
                output_geometry,
            ),
            Self::OpenFade(open) => output_owned_animation_visible(
                &open.destination.output_name,
                output_name,
                open.geometry_outer,
                open.shadow.as_ref().map(|shadow| shadow.geometry),
                output_geometry,
            ),
            Self::Resize(resize) => resize.outputs.visible_on(
                shadow_grown(resize.geometry_outer, resize.shadow.as_ref()),
                output_name,
                output_geometry,
            ),
            Self::Damage(damage) => {
                (!damage.exclusive_output || damage.output_name == output_name)
                    && damage.geometry.overlaps(output_geometry)
            }
            Self::DimAround(dim) => dim.output_name() == output_name,
        }
    }

    pub(crate) fn is_special(&self) -> bool {
        match self {
            Self::Surface(surface) => surface.special,
            Self::Projected(_) => false,
            Self::Blur(blur) => blur.special,
            Self::Border(border) | Self::Wallpaper(border) => border.special,
            Self::Solid(_) => false,
            Self::Memory(_) => false,
            Self::Text(text) => text.special,
            Self::CloseFade(close) => close.special,
            Self::OpenFade(open) => open.special,
            Self::Resize(resize) => resize.special,
            Self::Damage(damage) => damage.special,
            Self::DimAround(dim) => dim.is_special(),
        }
    }

    pub(crate) fn has_framebuffer_effect(&self) -> bool {
        match self {
            Self::Blur(_) => true,
            Self::Surface(surface) => surface.has_protocol_blur(),
            Self::OpenFade(open) => {
                !open.protocol_blurs.is_empty()
                    || open.blur.is_some()
                    || open.destination.has_protocol_blur()
            }
            Self::Resize(resize) => {
                !resize.protocol_blurs.is_empty()
                    || resize.blur.is_some()
                    || resize.destination.has_protocol_blur()
            }
            _ => false,
        }
    }
}

pub(crate) struct PointerTarget {
    pub(crate) surface: Option<WlSurface>,
    pub(crate) location: Point<f64, Logical>,
    pub(crate) focus_surface: WlSurface,
    /// set only on compositor-owned window space `general.resize_on_border`
    /// lets a bare press resize; see [`border_resize`]
    pub(crate) resize_edge: Option<ResizeEdge>,
    pub(crate) tab: Option<super::tabs::TabHit>,
}

impl ShellState {
    pub(crate) fn special_workspace_presented_at(&self, point: Point<f64, Logical>) -> bool {
        if !self.desktop.special_workspace_visible() {
            return false;
        }
        let Some((_, bounds)) = self.presented_special_output() else {
            return false;
        };
        let right = bounds.location.0.saturating_add(bounds.size.0);
        let bottom = bounds.location.1.saturating_add(bounds.size.1);
        point.x >= f64::from(bounds.location.0)
            && point.y >= f64::from(bounds.location.1)
            && point.x < f64::from(right)
            && point.y < f64::from(bottom)
    }

    /// the special workspace's dimmer, which composes with every other
    /// dimmer on its output rather than stacking under it
    pub(crate) fn special_dim_element(&self) -> Option<SceneElement> {
        let (output_name, bounds) = self.presented_special_output()?;
        let visibility = self
            .special_workspace_transition_visibility(true)
            .unwrap_or(1.0);
        super::DimAroundRequest::new(
            sweets_config::DimAround::new(self.special_dim),
            output_name,
            bounds,
            false,
        )?
        .at(visibility)
    }

    /// the exact desktop backdrop, below the special dimmer and windows
    pub(crate) fn special_blur_element(&mut self) -> Option<SceneElement> {
        if !self.special_blur || !self.blur.enabled() {
            self.special_blur_visual.last = None;
            return None;
        }
        let Some((output_name, bounds)) = self.presented_special_output() else {
            self.special_blur_visual.last = None;
            return None;
        };
        let output_name = output_name.to_owned();
        let visibility = self
            .special_workspace_transition_visibility(true)
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        if visibility == 0.0 {
            self.special_blur_visual.last = None;
            return None;
        }
        let parameters = SpecialBlurParameters {
            output_name: output_name.clone(),
            bounds,
            strength: self.blur.strength(),
            finish: self.blur.finish(),
            alpha_bits: visibility.to_bits(),
        };
        if self.special_blur_visual.last.as_ref() != Some(&parameters) {
            self.special_blur_visual.commit.increment();
            self.special_blur_visual.last = Some(parameters);
        }
        Some(SceneElement::Blur(SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: self.special_blur_visual.id.clone(),
            commit: self.special_blur_visual.commit,
            geometry: Rectangle::new(bounds.location.into(), bounds.size.into()),
            radius: Default::default(),
            regions: None,
            clip: None,
            mode: sweets_config::BlurMode::Scene,
            strength: self.blur.strength(),
            finish: self.blur.finish(),
            alpha: visibility,
            alpha_mask: None,
            output_name,
            exclusive_output: true,
            special: true,
        }))
    }

    /// replaces every dimmer request in elements with one dimmer per output
    pub(crate) fn resolve_dim_around(&mut self, elements: &mut Vec<SceneElement>) {
        self.dim_around.resolve(elements);
    }

    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        let overview = self.presented_overview();
        let mut scene = self.unmanaged_x11_scene_surfaces();
        self.project_unmanaged_surfaces(overview.as_ref(), &mut scene);
        for id in self.visual_presentation_order() {
            scene.extend(self.view_scene_surfaces(overview.as_ref(), id));
        }
        scene
    }

    /// one view's part of `scene_surfaces`
    fn view_scene_surfaces(
        &self,
        overview: Option<&super::overview::OverviewPresentation>,
        id: ViewId,
    ) -> Vec<SceneSurface> {
        if self.tab_member_visibility(id)
            == Some(super::transition::visibility::VisibilityDirection::Out)
        {
            return Vec::new();
        }
        let Some(frame) = self.window_visual_frame(id) else {
            return Vec::new();
        };
        let appearance = frame.appearance();
        let root = frame.root().clone();
        let mut surfaces = PopupManager::popups_for_surface(&root)
            .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
            .map(|(popup, offset)| {
                let (opacity, protocol_blur) = match &popup {
                    PopupKind::Xdg(_) => (
                        if self.gaming_mode {
                            1.0
                        } else {
                            appearance.popup_opacity()
                        },
                        self.protocol_blur_for_popup(appearance),
                    ),
                    _ => (1.0, self.protocol_blur_for_appearance(appearance)),
                };
                let projection = frame
                    .geometry()
                    .popup_projection(offset, effective_geometry(&popup));
                SceneSurface {
                    snapshot_opacity: None,
                    surface: popup.wl_surface().clone(),
                    location: projection.surface_location,
                    clip: frame.output_clip(),
                    visibility: Some(projection.visibility),
                    output_name: frame.output_name().to_owned(),
                    image: SceneViewImage::Unrelated,
                    damage_policy: SurfaceDamagePolicy::Tracked,
                    rounding: None,
                    border_ring: None,
                    opacity,
                    protocol_blur,
                    optimized_blur_source: false,
                    exclusive_output: frame.output_clip().is_some(),
                    special: frame.special(),
                }
            })
            .collect::<Vec<_>>();
        let mut root = frame.root_scene_surface(self.protocol_blur_for_appearance(appearance));
        // callback scenes identify every live root, even without a display cache entry
        root.image = SceneViewImage::Refresh(id.into());
        surfaces.push(root);
        self.project_scene_surfaces(overview, id, &mut surfaces);
        surfaces
    }

    /// whether `scene_surfaces` shows `surface` or the window it is part of
    pub(crate) fn scene_contains_surface(&self, surface: &WlSurface) -> bool {
        !self.shown_window_surfaces(surface).is_empty()
    }

    /// the part of `scene_surfaces` that belongs to the window of `surface`, with its popups.
    /// Empty when the scene does not show `surface`
    pub(crate) fn shown_window_surfaces(&self, surface: &WlSurface) -> Vec<SceneSurface> {
        let root = root_surface(surface);
        let shown = |scene: &[SceneSurface]| {
            scene
                .iter()
                .any(|visible| visible.surface == root && visible.has_visible_area())
        };
        if self
            .unmanaged_x11
            .iter()
            .any(|window| window.root.as_ref() == Some(&root))
        {
            let mut scene = self.unmanaged_x11_scene_surfaces();
            self.project_unmanaged_surfaces(self.presented_overview().as_ref(), &mut scene);
            if shown(&scene) {
                return scene;
            }
        }
        // the scene takes popups from this tree, so it decides the owner too
        let popup = self.popup_is_mapped(&root);
        let Some(id) = self
            .views
            .iter()
            .find(|view| {
                view.root_surface() == &root
                    || popup
                        && PopupManager::popups_for_surface(view.root_surface())
                            .any(|(popup, _)| popup.wl_surface() == &root)
            })
            .map(|view| view.id())
        else {
            return Vec::new();
        };
        if !self.visual_presentation_order().contains(&id) {
            return Vec::new();
        }
        let scene = self.view_scene_surfaces(self.presented_overview().as_ref(), id);
        if shown(&scene) { scene } else { Vec::new() }
    }

    fn outgoing_elements_for_capture(
        &self,
        presentation: &super::OutgoingPresentation,
        purpose: ScenePurpose,
        detached: bool,
    ) -> Vec<SceneElement> {
        match purpose.block_out(presentation.block_out()) {
            Some(sweets_config::BlockOutStyle::Hide) => Vec::new(),
            Some(sweets_config::BlockOutStyle::Black) => {
                let mut elements = self.outgoing_tab_elements(presentation);
                elements.push(SceneElement::Border(presentation.block_out_element()));
                elements
            }
            None => self.outgoing_scene_elements(presentation, detached),
        }
    }

    /// assembles the scene for one purpose
    pub(crate) fn scene_elements(&mut self, purpose: ScenePurpose) -> Vec<SceneElement> {
        let overview = self.overview_scene(purpose);
        let ids = self.visual_presentation_order();
        let visually_focused = self.visually_focused_view();
        // off in an ordinary session; see `audit::CoverageProbe`.
        let probing = self.drawn_coverage_probe_is_enabled();
        let mut drawn = Vec::new();
        let mut insert_hint = self.insert_hint_element();
        let mut elements = self
            .unmanaged_x11_scene_surfaces_for(purpose)
            .into_iter()
            .map(|surface| self.project_unmanaged_element(overview.as_ref(), surface))
            .collect::<Vec<_>>();
        // detached images keep the order they had in the source scene, so a
        // closing window never jumps above a sibling it was drawn under
        let mut detached = self
            .outgoing_of(super::OutgoingKind::is_detached)
            .collect::<Vec<_>>();
        detached.sort_by_key(|presentation| presentation.source_rank());
        for presentation in detached {
            let start = elements.len();
            elements.extend(self.outgoing_elements_for_capture(presentation, purpose, true));
            self.project_outgoing_run(
                overview.as_ref(),
                presentation,
                &mut elements,
                start,
                purpose,
            );
        }
        for id in ids {
            if !self.overview_run_drawn(overview.as_deref(), id, !purpose.may_block()) {
                continue;
            }
            if self
                .outgoing_of(super::OutgoingKind::is_detached)
                .any(|presentation| presentation.view_id() == id)
            {
                continue;
            }
            let Some(index) = self.views.iter().position(|view| view.id() == id) else {
                continue;
            };
            let Some(frame) = self.window_visual_frame_for_scene(id) else {
                continue;
            };
            let geometry = frame.geometry();
            let outer = geometry.outer();
            let content = geometry.content();
            let output_name = frame.output_name().to_owned();
            let appearance = frame.appearance();
            let block_out = purpose.block_out(appearance.block_out());
            if block_out == Some(sweets_config::BlockOutStyle::Hide) {
                if insert_hint.as_ref().is_some_and(|(_, placement)| {
                    matches!(placement,
                        super::insert_hint::HintPlacement::AboveBar(owner)
                        | super::insert_hint::HintPlacement::BelowWindow(owner) if *owner == id)
                }) {
                    insert_hint = None;
                }
                continue;
            }
            let radius = appearance.corner_radius();
            let snapshot_owner = frame.snapshot_owner();
            let exclusive_output = frame.output_clip().is_some();
            let slide_clip = frame.slide_clip();
            let root = frame.root().clone();
            let special = frame.special();
            let blocked = block_out.is_some();
            let run_start = elements.len();
            let bar = self.presented_tab_bar(id);
            let tab_placement = bar.as_ref().map(|bar| self.tab_placement(id, &frame, bar));
            let dim_around = self.view_dim_around(id, appearance, &output_name, special);
            // the dimmer is not part of the object, so it follows a
            // transition's progress rather than the alpha the object is drawn at
            let mut dim_strength = 1.0;
            'view: {
                if let Some(sample) = self.resize_scene_sample(id) {
                    let mut destination =
                        frame.root_scene_surface(self.protocol_blur_for_appearance(appearance));
                    destination.location =
                        self.views[index].surface_location(sample.target.content);
                    destination.clip = Some(Rectangle::new(
                        sample.target.content.location.into(),
                        sample.target.content.size.into(),
                    ));
                    destination.image = SceneViewImage::Unrelated;
                    let protocol_blurs = self.views[index]
                        .motion
                        .as_ref()
                        .and_then(crate::shell::transition::motion::GeometryMotion::as_resize)
                        .map(|resize| {
                            resize.retained_protocol_blurs(
                                destination.retained_protocol_blurs(),
                                destination.protocol_blur.map(|blur| blur.alpha),
                            )
                        })
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|effect| {
                            effect.projected_resize(
                                sample.target.content,
                                sample.drawn.content,
                                sample.radius,
                            )
                        })
                        .map(|mut effect| {
                            effect.alpha *= sample.visibility;
                            effect
                        })
                        .collect();
                    let fill = self.border_fill(id, visually_focused, &output_name);
                    let borders = self.views[index]
                        .border_elements(
                            sample.drawn.outer,
                            sample.drawn.content,
                            fill,
                            &output_name,
                            sample.radius,
                        )
                        .into_iter()
                        .map(|mut border| {
                            border.snapshot_owner = snapshot_owner;
                            border.special = special;
                            border.fill = border.fill.scaled(sample.visibility);
                            border
                        })
                        .collect();
                    let blur = if appearance.forced_blur()
                        && !crate::protocol::surface_tree_has_blur(&root)
                    {
                        Some(self.views[index].blur_element(
                            sample.drawn.content,
                            ViewBlurParameters {
                                radius: sample.radius,
                                mode: appearance.blur_mode(),
                                strength: appearance.blur_strength(),
                                finish: appearance.blur_finish(),
                                alpha: sweets_config::ViewOpacity::clamped(
                                    appearance.backdrop_attenuation().value() * sample.visibility,
                                ),
                            },
                            &output_name,
                            special,
                        ))
                    } else {
                        self.views[index].disable_blur();
                        None
                    };
                    let fallback_blur = blur.clone().map(|mut blur| {
                        blur.geometry = Rectangle::new(
                            sample.target.content.location.into(),
                            sample.target.content.size.into(),
                        );
                        blur.radius = appearance.corner_radius();
                        blur
                    });
                    let dim = self.views[index]
                        .dim_element(
                            sample.drawn.content,
                            appearance.dim(),
                            &output_name,
                            sample.radius,
                            special,
                        )
                        .map(|mut dim| {
                            dim.snapshot_owner = snapshot_owner;
                            dim.fill = dim.fill.scaled(sample.visibility);
                            dim
                        });
                    // the shadow follows the rectangle the renderer is drawing
                    // rather than the slot, so a window travelling to a new
                    // size carries it instead of leaving one behind
                    let shadow = self
                        .scene_shadow_for_view(
                            index,
                            sample.drawn.outer,
                            sample.drawn.content,
                            sample.radius,
                            appearance,
                            &output_name,
                            visually_focused,
                        )
                        .map(|mut shadow| {
                            shadow.fill = shadow.fill.scaled(sample.visibility);
                            shadow
                        });
                    let fallback_shadow = fallback_shadow_element(
                        sample.target.outer,
                        sample.target.content,
                        appearance.corner_radius(),
                        appearance.shadow(),
                        self.shadow_fill(id, visually_focused, &output_name),
                        &output_name,
                        special,
                    );
                    elements.push(SceneElement::Resize(Box::new(SceneResize {
                        view_id: id,
                        generation: sample.generation,
                        source_outer: sample.source.outer,
                        source_content: sample.source.content,
                        target_outer: sample.target.outer,
                        target_content: sample.target.content,
                        geometry_outer: sample.drawn.outer,
                        geometry_content: sample.drawn.content,
                        crop_content: sample.geometry.content,
                        opacity: sample.opacity,
                        radius: sample.radius,
                        frozen_content: sample.frozen_content,
                        outputs: self.views[index].motion.as_ref().map_or_else(
                            || ResizeOutputOwnership::confined(output_name.clone()),
                            ResizeOutputOwnership::of_motion,
                        ),
                        destination,
                        content_revision: self.views[index].content_revision(),
                        protocol_blurs,
                        blur,
                        fallback_blur,
                        dim,
                        fallback_dim: fallback_dim_element(
                            sample.target.content,
                            appearance.dim(),
                            &output_name,
                            appearance.corner_radius(),
                            special,
                        ),
                        borders,
                        fallback_borders: resize_fallback_borders(
                            sample.target.outer,
                            sample.target.content,
                            fill,
                            &output_name,
                            appearance.corner_radius(),
                            special,
                        ),
                        shadow,
                        fallback_shadow,
                        special,
                    })));
                    if let Some(damage) = self.resize_damage(id) {
                        elements.push(SceneElement::Damage(damage));
                    }
                    break 'view;
                }
                if let Some(sample) = self.special_workspace_scene_sample(id) {
                    dim_strength = self
                        .special_workspace_transition_visibility(true)
                        .unwrap_or(1.0);
                    // the overlay slides as one frame, so what it carries past the
                    // output edge must stay outside that frame
                    let slide_clip = frame.output_clip().map(|output| {
                        let moved =
                            Rectangle::new(output.loc + Point::from(sample.offset), output.size);
                        output
                            .intersection(moved)
                            .unwrap_or_else(|| Rectangle::new(moved.loc, (0, 0).into()))
                    });
                    let mut destination =
                        frame.root_scene_surface(self.protocol_blur_for_appearance(appearance));
                    let mut protocol_blurs = destination.retained_protocol_blurs();
                    for effect in &mut protocol_blurs {
                        effect.alpha *= sample.visibility;
                        project_window_blur(effect, sample.outer, sample.scale, sample.offset);
                        clip_blur(effect, slide_clip);
                    }
                    let fill = self.border_fill(id, visually_focused, &output_name);
                    let fallback_borders = self.views[index]
                        .border_elements(outer, content, fill, &output_name, radius)
                        .into_iter()
                        .map(|mut border| {
                            border.snapshot_owner = snapshot_owner;
                            border.special = special;
                            border
                        })
                        .collect::<Vec<_>>();
                    destination.border_ring =
                        fallback_borders.first().map(|border| border.id.clone());
                    let borders = if sample.effect == sweets_config::WindowAnimationType::Fade {
                        fallback_borders
                            .iter()
                            .cloned()
                            .map(|mut border| {
                                border.fill = border.fill.scaled(sample.visibility);
                                border.clip = slide_clip;
                                border
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let fallback_blur =
                        self.scene_blur_for_view(index, content, appearance, &output_name);
                    let blur = fallback_blur.clone().map(|mut blur| {
                        blur.alpha *= sample.visibility;
                        project_window_blur(&mut blur, sample.outer, sample.scale, sample.offset);
                        clip_blur(&mut blur, slide_clip);
                        blur
                    });
                    let fallback_dim = self.views[index]
                        .dim_element(content, appearance.dim(), &output_name, radius, special)
                        .map(|mut dim| {
                            dim.snapshot_owner = snapshot_owner;
                            dim
                        });
                    let dim = fallback_dim
                        .clone()
                        .filter(|_| sample.effect == sweets_config::WindowAnimationType::Fade)
                        .map(|mut dim| {
                            dim.fill = dim.fill.scaled(sample.visibility);
                            dim
                        });
                    // the shadow is projected like the backdrop, except under a
                    // shader, which draws it from its own texture
                    let fallback_shadow = self.scene_shadow_for_view(
                        index,
                        outer,
                        content,
                        radius,
                        appearance,
                        &output_name,
                        visually_focused,
                    );
                    let shaded = sample.effect == sweets_config::WindowAnimationType::Shader;
                    let shadow = fallback_shadow
                        .clone()
                        .filter(|_| !shaded)
                        .map(|mut shadow| {
                            shadow.fill = shadow.fill.scaled(sample.visibility);
                            project_window_shadow(
                                &mut shadow,
                                sample.outer,
                                sample.scale,
                                sample.offset,
                            );
                            shadow.clip = slide_clip;
                            shadow
                        });
                    elements.push(SceneElement::OpenFade(Box::new(SceneOpenFade {
                        view_id: id,
                        generation: sample.generation,
                        outer: sample.outer,
                        content: sample.content,
                        geometry_outer: sample.geometry_outer,
                        opacity: appearance.opacity(),
                        radius,
                        fade: sample.visibility,
                        effect: sample.effect,
                        destination,
                        content_revision: self.views[index].content_revision(),
                        visual_epoch: appearance.visual_epoch(),
                        protocol_blurs,
                        blur,
                        fallback_blur,
                        dim,
                        fallback_dim,
                        borders,
                        fallback_borders,
                        shadow,
                        fallback_shadow,
                        special,
                        clip: slide_clip,
                    })));
                    break 'view;
                }
                if let Some(sample) = self.open_fade_scene_sample(id) {
                    dim_strength = sample.visibility;
                    let mut destination =
                        frame.root_scene_surface(self.protocol_blur_for_appearance(appearance));
                    let mut protocol_blurs = self.views[index]
                        .open
                        .as_ref()
                        .map(|open| {
                            open.retained_protocol_blurs(
                                destination.retained_protocol_blurs(),
                                destination.protocol_blur.map(|blur| blur.alpha),
                            )
                        })
                        .unwrap_or_default();
                    for effect in &mut protocol_blurs {
                        effect.alpha *= sample.fade;
                        project_window_blur(effect, sample.outer, sample.scale, sample.offset);
                    }
                    let fill = self.border_fill(id, visually_focused, &output_name);
                    let fallback_borders = self.views[index]
                        .border_elements(outer, content, fill, &output_name, radius)
                        .into_iter()
                        .map(|mut border| {
                            border.snapshot_owner = snapshot_owner;
                            border.special = special;
                            border
                        })
                        .collect::<Vec<_>>();
                    destination.border_ring =
                        fallback_borders.first().map(|border| border.id.clone());
                    let borders = if sample.effect == sweets_config::WindowAnimationType::Fade {
                        fallback_borders
                            .iter()
                            .cloned()
                            .map(|mut border| {
                                border.fill = border.fill.scaled(sample.fade);
                                border
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let fallback_blur =
                        self.scene_blur_for_view(index, content, appearance, &output_name);
                    let blur = fallback_blur.clone().map(|mut blur| {
                        blur.alpha *= sample.fade;
                        project_window_blur(&mut blur, sample.outer, sample.scale, sample.offset);
                        blur
                    });
                    let fallback_dim = self.views[index]
                        .dim_element(content, appearance.dim(), &output_name, radius, special)
                        .map(|mut dim| {
                            dim.snapshot_owner = snapshot_owner;
                            dim
                        });
                    let dim = fallback_dim
                        .clone()
                        .filter(|_| sample.effect == sweets_config::WindowAnimationType::Fade)
                        .map(|mut dim| {
                            dim.fill = dim.fill.scaled(sample.fade);
                            dim
                        });
                    // the shadow is projected like the backdrop, except under a
                    // shader, which draws it from its own texture
                    let fallback_shadow = self.scene_shadow_for_view(
                        index,
                        outer,
                        content,
                        radius,
                        appearance,
                        &output_name,
                        visually_focused,
                    );
                    let shaded = sample.effect == sweets_config::WindowAnimationType::Shader;
                    let shadow = fallback_shadow
                        .clone()
                        .filter(|_| !shaded)
                        .map(|mut shadow| {
                            shadow.fill = shadow.fill.scaled(sample.fade);
                            project_window_shadow(
                                &mut shadow,
                                sample.outer,
                                sample.scale,
                                sample.offset,
                            );
                            shadow
                        });
                    elements.push(SceneElement::OpenFade(Box::new(SceneOpenFade {
                        view_id: id,
                        generation: sample.generation,
                        outer: sample.outer,
                        content: sample.content,
                        geometry_outer: sample.geometry_outer,
                        opacity: appearance.opacity(),
                        radius,
                        fade: sample.fade,
                        effect: sample.effect,
                        destination,
                        content_revision: self.views[index].content_revision(),
                        visual_epoch: appearance.visual_epoch(),
                        protocol_blurs,
                        blur,
                        fallback_blur,
                        dim,
                        fallback_dim,
                        borders,
                        fallback_borders,
                        shadow,
                        fallback_shadow,
                        special,
                        clip: None,
                    })));
                    if let Some(damage) = self.open_fade_damage(id) {
                        elements.push(SceneElement::Damage(damage));
                    }
                    break 'view;
                }
                // clip that removes the whole view draws nothing to judge
                let clipped_away = frame
                    .output_clip()
                    .is_some_and(|clip| geometry.content_rectangle().intersection(clip).is_none());
                if probing && !clipped_away {
                    drawn.push(super::audit::DrawnSample {
                        view_id: id,
                        drawn_size: content.size,
                        committed_size: self.views[index].committed_size(),
                    });
                }
                for (popup, offset) in PopupManager::popups_for_surface(&root)
                    .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                {
                    let is_xdg = matches!(&popup, PopupKind::Xdg(_));
                    let (opacity, protocol_blur) = if is_xdg {
                        (
                            if self.gaming_mode {
                                1.0
                            } else {
                                appearance.popup_opacity()
                            },
                            self.protocol_blur_for_popup(appearance),
                        )
                    } else {
                        (1.0, self.protocol_blur_for_appearance(appearance))
                    };
                    let projection = frame
                        .geometry()
                        .popup_projection(offset, effective_geometry(&popup));
                    elements.push(SceneElement::Surface(SceneSurface {
                        snapshot_opacity: None,
                        surface: popup.wl_surface().clone(),
                        location: projection.surface_location,
                        clip: frame.output_clip(),
                        visibility: Some(projection.visibility),
                        output_name: output_name.clone(),
                        image: SceneViewImage::Unrelated,
                        damage_policy: SurfaceDamagePolicy::Tracked,
                        rounding: None,
                        border_ring: None,
                        opacity,
                        protocol_blur,
                        optimized_blur_source: false,
                        exclusive_output,
                        special,
                    }));
                    if is_xdg {
                        let forced = appearance.forced_popup_blur()
                            && !crate::protocol::surface_tree_has_blur(popup.wl_surface());
                        let blur = popup_blur_element(
                            popup.wl_surface(),
                            forced
                                .then(|| self.protocol_blur_for_popup(appearance))
                                .flatten(),
                            projection.visibility,
                            &output_name,
                            special,
                        );
                        if let Some(mut blur) = blur {
                            blur.exclusive_output = exclusive_output;
                            clip_blur(&mut blur, slide_clip);
                            elements.push(SceneElement::Blur(blur));
                        }
                    }
                }
                let mut root_surface =
                    frame.root_scene_surface(self.protocol_blur_for_appearance(appearance));
                let fill = self.border_fill(id, visually_focused, &output_name);
                let borders =
                    self.views[index].border_elements(outer, content, fill, &output_name, radius);
                root_surface.border_ring = borders.first().map(|border| border.id.clone());
                if let Some(mut dim) = self.views[index].dim_element(
                    content,
                    appearance.dim(),
                    &output_name,
                    radius,
                    special,
                ) {
                    dim.snapshot_owner = snapshot_owner;
                    dim.exclusive_output = exclusive_output;
                    dim.clip = slide_clip;
                    elements.push(SceneElement::Border(dim));
                }
                elements.push(SceneElement::Surface(root_surface));
                if let Some(mut blur) =
                    self.scene_blur_for_view(index, content, appearance, &output_name)
                {
                    blur.exclusive_output = exclusive_output;
                    clip_blur(&mut blur, slide_clip);
                    elements.push(SceneElement::Blur(blur));
                }
                elements.extend(
                    borders
                        .into_iter()
                        .map(|mut border| {
                            border.snapshot_owner = snapshot_owner;
                            border.exclusive_output = exclusive_output;
                            border.clip = slide_clip;
                            border.special = special;
                            border
                        })
                        .map(SceneElement::Border),
                );
                // bottom-most of the view's own run: below its ring, below
                // its backdrop effect and below its content, so nothing it
                // casts is drawn over the window casting it
                if let Some(mut shadow) = self.scene_shadow_for_view(
                    index,
                    outer,
                    content,
                    radius,
                    appearance,
                    &output_name,
                    visually_focused,
                ) {
                    shadow.snapshot_owner = snapshot_owner;
                    shadow.exclusive_output = exclusive_output;
                    shadow.clip = slide_clip;
                    elements.push(SceneElement::Border(shadow));
                }
                if let Some(mut damage) =
                    self.views[index].rounding_damage(radius, outer, &output_name, special)
                {
                    damage.exclusive_output = exclusive_output;
                    elements.push(SceneElement::Damage(damage));
                }
                if let Some(damage) = self.movement_damage(id) {
                    elements.push(SceneElement::Damage(damage));
                }
            }
            // below everything the view draws, and inside the run so a
            // blocked capture drops it with the rest of the owner
            if let Some(request) = &dim_around {
                elements.extend(request.at(dim_strength));
            }
            if blocked {
                elements.truncate(run_start);
                let mut block_out = self.views[index].block_out_element(
                    outer,
                    &output_name,
                    exclusive_output,
                    special,
                );
                block_out.clip = slide_clip;
                elements.push(SceneElement::Border(block_out));
            }
            if let Some((bar, tab_placement)) = bar.zip(tab_placement) {
                let mut tabs = self.tab_elements(
                    &bar,
                    tab_placement.outer,
                    &tab_placement.output_name,
                    tab_placement.confined,
                    tab_placement.special,
                    tab_placement.clip,
                    tab_placement.transform,
                );
                if self.tab_labels_blocked(&bar, purpose) {
                    tabs.retain(|element| !matches!(element, SceneElement::Text(_)));
                }
                elements.splice(run_start..run_start, tabs);
                if insert_hint.as_ref().is_some_and(|(_, placement)| {
                    *placement == super::insert_hint::HintPlacement::AboveBar(id)
                }) {
                    elements.splice(
                        run_start..run_start,
                        insert_hint
                            .take()
                            .map(|(hint, _)| SceneElement::Border(hint)),
                    );
                }
            }
            self.project_view_run(overview.as_ref(), id, &mut elements, run_start, purpose);
            if insert_hint.as_ref().is_some_and(|(_, placement)| {
                *placement == super::insert_hint::HintPlacement::BelowWindow(id)
            }) {
                let hint_start = elements.len();
                elements.extend(
                    insert_hint
                        .take()
                        .map(|(hint, _)| SceneElement::Border(hint)),
                );
                self.project_overview_hint(
                    overview.as_ref(),
                    id,
                    &mut elements,
                    hint_start,
                    purpose,
                );
            }
        }
        elements.extend(
            insert_hint
                .filter(|(_, placement)| {
                    matches!(placement, super::insert_hint::HintPlacement::BelowWindow(_))
                })
                .map(|(hint, _)| SceneElement::Border(hint)),
        );

        for presentation in self.outgoing_of(super::OutgoingKind::is_vacated_slot) {
            let start = elements.len();
            elements.extend(self.outgoing_elements_for_capture(presentation, purpose, false));
            self.project_outgoing_run(
                overview.as_ref(),
                presentation,
                &mut elements,
                start,
                purpose,
            );
        }
        elements.extend(
            self.workspace_transition_damages()
                .into_iter()
                .map(SceneElement::Damage),
        );
        if probing {
            self.observe_drawn_coverage(&drawn);
        }
        elements.retain(|element| match element {
            SceneElement::Text(text) => text.allowed(purpose),
            _ => true,
        });
        if let Some(tiles) = &overview {
            elements.splice(0..0, self.overview_hint_elements(tiles, purpose));
            elements.splice(
                0..0,
                self.overview_number_elements(tiles, !purpose.may_block()),
            );
        }
        elements.extend(self.overview_chrome(overview.as_ref(), purpose));
        elements
    }

    pub(super) fn scene_blur_for_view(
        &mut self,
        index: usize,
        content: LayoutRect,
        appearance: PresentedAppearance,
        output_name: &str,
    ) -> Option<SceneBlur> {
        let enabled = appearance.forced_blur()
            && !crate::protocol::surface_tree_has_blur(self.views.get(index)?.root_surface());
        if !enabled {
            self.views[index].disable_blur();
            return None;
        }
        let id = self.views[index].id();
        let special = self.presented_is_special(id);
        Some(self.views[index].blur_element(
            content,
            ViewBlurParameters {
                radius: appearance.corner_radius(),
                mode: appearance.blur_mode(),
                strength: appearance.blur_strength(),
                finish: appearance.blur_finish(),
                alpha: appearance.backdrop_attenuation(),
            },
            output_name,
            special,
        ))
    }

    /// the shadow one view is drawn with, at its settled geometry
    #[expect(
        clippy::too_many_arguments,
        reason = "one shaped fill needs its view, its two rectangles, its radius \
                  and its scene placement"
    )]
    pub(super) fn scene_shadow_for_view(
        &mut self,
        index: usize,
        outer: LayoutRect,
        content: LayoutRect,
        radius: sweets_config::CornerRadius,
        appearance: PresentedAppearance,
        output_name: &str,
        visually_focused: Option<ViewId>,
    ) -> Option<SceneBorder> {
        let id = self.views.get(index)?.id();
        let fill = self.shadow_fill(id, visually_focused, output_name);
        let special = self.presented_is_special(id);
        let config = appearance.shadow();
        let geometry = config
            .map(|config| super::appearance::shadow::geometry(outer, content, radius, config));
        self.views[index].shadow_element(
            geometry,
            config.map_or(0, |config| config.power().value()),
            fill,
            output_name,
            special,
        )
    }

    pub(super) fn protocol_blur_for_appearance(
        &self,
        appearance: PresentedAppearance,
    ) -> Option<SceneProtocolBlur> {
        (appearance.blur_enabled() && !appearance.blur_vetoed()).then_some(SceneProtocolBlur {
            snapshot_alpha: None,
            mode: appearance.blur_mode(),
            strength: appearance.blur_strength(),
            finish: appearance.blur_finish(),
            alpha: backdrop_blur_alpha(
                appearance.opacity_value(),
                appearance.backdrop_attenuation(),
            ),
            radius: Default::default(),
            visual_epoch: appearance.visual_epoch(),
        })
    }

    pub(super) fn protocol_blur_for_popup(
        &self,
        appearance: PresentedAppearance,
    ) -> Option<SceneProtocolBlur> {
        appearance
            .popup_protocol_blur_enabled()
            .then_some(SceneProtocolBlur {
                snapshot_alpha: None,
                mode: appearance.popup_blur_mode(),
                strength: appearance.blur_strength(),
                finish: appearance.blur_finish(),
                alpha: backdrop_blur_alpha(
                    appearance.popup_opacity_value(),
                    appearance.backdrop_attenuation(),
                ),
                radius: appearance.popup_corner_radius(),
                visual_epoch: appearance.visual_epoch(),
            })
    }

    pub(super) fn effective_corner_radius(
        &self,
        id: ViewId,
        presented_outer: LayoutRect,
    ) -> sweets_config::CornerRadius {
        self.corner_radius_for(
            id,
            presented_outer,
            self.desktop.is_fullscreen(id) || self.desktop.is_maximized_to_edges(id),
        )
    }

    pub(super) fn corner_radius_for(
        &self,
        id: ViewId,
        presented_outer: LayoutRect,
        square: bool,
    ) -> sweets_config::CornerRadius {
        let rule = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.opening_decision())
            .and_then(|decision| decision.policy().corner_radius());
        resolved_corner_radius(
            self.window.corner_radius(),
            self.desktop.style_corner_radius(id),
            rule,
            square,
            self.desktop
                .smart_gaps_suppress_corner_radius(id, presented_outer),
        )
    }

    pub(super) fn scene_rounding(
        &self,
        radius: sweets_config::CornerRadius,
        content: LayoutRect,
    ) -> Option<SceneRounding> {
        (!radius.is_zero()).then_some(SceneRounding {
            geometry: Rectangle::new(content.location.into(), content.size.into()),
            radius,
        })
    }

    /// whether ordinary pointer targeting first needs to settle a transform
    pub(crate) fn pointer_hit_needs_settle(&self) -> bool {
        self.workspace_is_driven()
            || self.views.iter().any(|view| {
                self.resize_is_transformed(view.id())
                    || view
                        .open
                        .as_ref()
                        .is_some_and(super::transition::open::OpeningPresentation::is_transformed)
            })
    }

    pub(crate) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        if let Some(target) = self.unmanaged_x11_under(point) {
            return Some(target);
        }
        self.managed_surface_under(point, |_| true)
    }

    pub(in crate::shell) fn close_reflow_window_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<&super::View> {
        let unmanaged = if self.special_workspace_presented_at(point) {
            self.special_unmanaged_x11_under(point)
        } else {
            self.unmanaged_x11_under(point)
        };
        if unmanaged.is_some() {
            return None;
        }
        let contains = |rect: LayoutRect| {
            Rectangle::<i32, Logical>::new(rect.location.into(), rect.size.into())
                .to_f64()
                .contains(point)
        };
        for id in self.desktop.stacking_top_to_bottom() {
            if self.desktop.is_closing(id) || !self.desktop.is_visible(id) {
                continue;
            }
            let Some(outer) = self.desktop.target(id) else {
                continue;
            };
            let Some(view) = self.views.iter().find(|view| view.id() == id) else {
                continue;
            };
            if self
                .desktop
                .tab_bar(id)
                .is_some_and(|bar| contains(bar.reservation.bar_for(outer)))
            {
                return None;
            }
            if contains(outer) {
                return Some(view);
            }
            if let Some(content) = self.desktop.content_target(id) {
                let geometry = super::appearance::window::WindowVisualGeometry::new(
                    outer,
                    content,
                    view.surface_location(content),
                );
                let popup_hit = PopupManager::popups_for_surface(view.root_surface())
                    .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                    .any(|(popup, offset)| {
                        let projection =
                            geometry.popup_projection(offset, effective_geometry(&popup));
                        under_from_surface_tree(
                            popup.wl_surface(),
                            point,
                            projection.surface_location,
                            WindowSurfaceType::ALL,
                        )
                        .is_some()
                    });
                if popup_hit {
                    return Some(view);
                }
            }
        }
        None
    }

    pub(in crate::shell) fn drop_tab_under(
        &self,
        point: impl Into<crate::desktop::MovePoint>,
        dragged: Option<ViewId>,
    ) -> Option<super::tabs::TabInsertion> {
        let point = point.into();
        let location = Point::from(point.location);
        if point.projected_workspace().is_none() && self.unmanaged_x11_under(location).is_some() {
            return None;
        }
        self.managed_surface_under(location, |id| {
            Some(id) != dragged
                && point.projected_workspace().is_none_or(|workspace| {
                    self.desktop.workspace_for_view(id) == Some(workspace.into())
                })
        })
        .and_then(|target| target.tab?.insertion)
    }

    pub(crate) fn special_surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        if let Some(target) = self.special_unmanaged_x11_under(point) {
            return Some(target);
        }
        self.managed_surface_under(point, |id| self.presented_is_special(id))
    }

    fn managed_surface_under(
        &self,
        point: Point<f64, Logical>,
        include: impl Fn(ViewId) -> bool,
    ) -> Option<PointerTarget> {
        let order = self
            .retained_background_input_order()
            .unwrap_or_else(|| self.visual_presentation_order());
        let special_visible = self.desktop.special_workspace_visible();
        // hoisted so a session with the policy off pays nothing per view
        let border_resize = self.border_resize.enabled();
        // the front-most window whose grab margin reaches this point, kept
        // until every window has declined it outright
        let mut margin: Option<PointerTarget> = None;
        for id in order {
            if !include(id)
                || (!special_visible && self.presented_is_special(id))
                || self.tab_member_visibility(id)
                    == Some(super::transition::visibility::VisibilityDirection::Out)
            {
                continue;
            }
            let Some(frame) = self.window_visual_frame(id) else {
                continue;
            };
            let geometry = frame.geometry();
            if let Some(hit) = self.tab_under(id, &frame, point) {
                return Some(PointerTarget {
                    surface: None,
                    location: point,
                    focus_surface: self
                        .views
                        .iter()
                        .find(|view| view.id() == hit.view())?
                        .root_surface()
                        .clone(),
                    resize_edge: None,
                    tab: Some(hit),
                });
            }
            if frame
                .output_clip()
                .is_some_and(|clip| !clip.to_f64().contains(point))
            {
                continue;
            }
            let resize_edge = border_resize
                .then(|| self.border_resize_edge(id, &frame, point))
                .flatten();
            let root = frame.root().clone();
            let content_rect = geometry.content_rectangle();
            let mut surfaces = PopupManager::popups_for_surface(&root)
                .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                .map(|(popup, offset)| {
                    let projection = geometry.popup_projection(offset, effective_geometry(&popup));
                    (
                        popup.wl_surface().clone(),
                        projection.surface_location,
                        None,
                    )
                })
                .collect::<Vec<_>>();
            surfaces.push((
                root.clone(),
                geometry.surface_location(),
                Some(content_rect),
            ));
            if let Some(target) = surfaces.into_iter().find_map(|(surface, location, clip)| {
                if clip.is_some_and(|clip| !clip.to_f64().contains(point)) {
                    return None;
                }
                under_from_surface_tree(&surface, point, location, WindowSurfaceType::ALL).map(
                    |(surface, location)| PointerTarget {
                        surface: Some(surface),
                        location: location.to_f64(),
                        focus_surface: root.clone(),
                        resize_edge: None,
                        tab: None,
                    },
                )
            }) {
                return Some(target);
            }
            let outer = geometry.outer_rectangle().to_f64();
            if outer.contains(point) && !content_rect.to_f64().contains(point) {
                return Some(PointerTarget {
                    surface: None,
                    location: point,
                    focus_surface: root,
                    resize_edge,
                    tab: None,
                });
            }
            if margin.is_none()
                && let Some(edge) = resize_edge
            {
                margin = Some(PointerTarget {
                    surface: None,
                    location: point,
                    focus_surface: root,
                    resize_edge: Some(edge),
                    tab: None,
                });
            }
        }
        margin
    }

    /// the edge a bare press at `point` would resize on this view's border or
    /// on the gap beside it
    fn border_resize_edge(
        &self,
        id: ViewId,
        frame: &super::appearance::window::WindowVisualFrame<'_>,
        point: Point<f64, Logical>,
    ) -> Option<ResizeEdge> {
        // a covering window is presented edge to edge and has no grabbable side
        if self.desktop.is_covering(id) {
            return None;
        }
        let geometry = frame.geometry();
        let bounds = self
            .desktop
            .output_bounds(frame.output_name())
            .map(|bounds| Rectangle::new(bounds.location.into(), bounds.size.into()));
        resize_edge_at(
            geometry.outer_rectangle(),
            geometry.content_rectangle(),
            self.border_resize.grab(),
            bounds,
            point,
        )
    }
}

/// narrows an effect to the part of the output a workspace slide leaves its owner
fn clip_blur(blur: &mut SceneBlur, clip: Option<Rectangle<i32, Logical>>) {
    let Some(clip) = clip else {
        return;
    };
    let geometry = blur
        .clip
        .map_or(Some(clip), |own| own.geometry.intersection(clip));
    // an empty clip drops the effect rather than leaving it unclipped
    let geometry = geometry.unwrap_or_else(|| Rectangle::new(clip.loc, (0, 0).into()));
    match blur.clip.as_mut() {
        Some(own) => own.geometry = geometry,
        None => {
            blur.clip = Some(SceneRounding {
                geometry,
                radius: sweets_config::CornerRadius::uniform(0),
            });
        }
    }
}

#[cfg(test)]
pub(super) fn project_opening_blur(effect: &mut SceneBlur, anchor: LayoutRect, scale: f64) {
    project_window_blur(effect, anchor, scale, (0, 0));
}

/// the drawn rectangle of one transition grown by the shadow it carries
fn shadow_grown(geometry: LayoutRect, shadow: Option<&SceneBorder>) -> Rectangle<i32, Logical> {
    let drawn = Rectangle::new(geometry.location.into(), geometry.size.into());
    shadow.map_or(drawn, |shadow| {
        let grown = super::appearance::shadow::union(
            geometry,
            LayoutRect::new(
                (shadow.geometry.loc.x, shadow.geometry.loc.y),
                (shadow.geometry.size.w, shadow.geometry.size.h),
            ),
        );
        Rectangle::new(grown.location.into(), grown.size.into())
    })
}

/// whether one output-owned transition is drawn on `output_name`
fn output_owned_animation_visible(
    owner: &str,
    output_name: &str,
    geometry: LayoutRect,
    shadow: Option<Rectangle<i32, Logical>>,
    output_geometry: Rectangle<i32, Logical>,
) -> bool {
    if owner != output_name {
        return false;
    }
    let drawn = Rectangle::new(geometry.location.into(), geometry.size.into());
    drawn.overlaps(output_geometry) || shadow.is_some_and(|shadow| shadow.overlaps(output_geometry))
}

pub(super) fn project_window_blur(
    effect: &mut SceneBlur,
    anchor: LayoutRect,
    scale: f64,
    offset: (i32, i32),
) {
    if (scale - 1.0).abs() < f64::EPSILON && offset == (0, 0) {
        return;
    }
    let project = |geometry: Rectangle<i32, Logical>| {
        super::transition::motion::transform_layout_rect(
            LayoutRect::new(
                (geometry.loc.x, geometry.loc.y),
                (geometry.size.w, geometry.size.h),
            ),
            anchor,
            scale,
            offset,
        )
        .map(|geometry| Rectangle::new(geometry.location.into(), geometry.size.into()))
    };
    if let Some(geometry) = project(effect.geometry) {
        effect.geometry = geometry;
    }
    if let Some(regions) = effect.regions.as_ref() {
        effect.regions = Some(std::sync::Arc::new(
            regions
                .iter()
                .filter_map(|region| project(*region))
                .collect(),
        ));
    }
    if let Some(clip) = effect.clip.as_mut()
        && let Some(geometry) = project(clip.geometry)
    {
        clip.geometry = geometry;
        clip.radius = scaled_corner_radius(clip.radius, scale);
    }
    effect.radius = scaled_corner_radius(effect.radius, scale);
    if let Some(SceneBlurAlphaMask {
        source: SceneBlurAlphaSource::Live { location, .. },
        ..
    }) = effect.alpha_mask.as_mut()
        && let Some(projected) = super::transition::motion::transform_layout_rect(
            LayoutRect::new((location.x, location.y), (1, 1)),
            anchor,
            scale,
            offset,
        )
    {
        *location = projected.location.into();
    }
}

/// projects one view's shadow through the same whole-object transform its
/// content takes, so a scaled or displaced window carries its shadow with it
/// rather than leaving a settled one behind at the slot
pub(super) fn project_window_shadow(
    shadow: &mut SceneBorder,
    anchor: LayoutRect,
    scale: f64,
    offset: (i32, i32),
) {
    if (scale - 1.0).abs() < f64::EPSILON && offset == (0, 0) {
        return;
    }
    let project = |geometry: Rectangle<i32, Logical>| {
        super::transition::motion::transform_layout_rect(
            LayoutRect::new(
                (geometry.loc.x, geometry.loc.y),
                (geometry.size.w, geometry.size.h),
            ),
            anchor,
            scale,
            offset,
        )
        .map(|geometry| Rectangle::new(geometry.location.into(), geometry.size.into()))
    };
    for rectangle in [&mut shadow.geometry, &mut shadow.shape, &mut shadow.content] {
        if let Some(projected) = project(*rectangle) {
            *rectangle = projected;
        }
    }
    shadow.content_radius = scaled_corner_radius(shadow.content_radius, scale);
    shadow.outer_radius = shadow
        .outer_radius
        .map(|radius| scaled_corner_radius(radius, scale));
    shadow.width = ((f64::from(shadow.width) * scale).round() as i32).max(0);
    if let SceneFillKind::Shadow {
        reach,
        power,
        radius,
    } = shadow.kind
    {
        shadow.kind = SceneFillKind::Shadow {
            reach: ((f64::from(reach) * scale).round() as i32).max(0),
            power,
            radius: scaled_corner_radius(radius, scale),
        };
    }
}

fn scaled_corner_radius(
    radius: sweets_config::CornerRadius,
    scale: f64,
) -> sweets_config::CornerRadius {
    sweets_config::CornerRadius::from_corners(radius.corners().map(|value| {
        (f64::from(value) * scale)
            .round()
            .clamp(0.0, f64::from(u16::MAX)) as u16
    }))
}

fn resize_fallback_borders(
    outer: LayoutRect,
    content: LayoutRect,
    fill: BorderFill,
    output_name: &str,
    radius: sweets_config::CornerRadius,
    special: bool,
) -> Vec<SceneBorder> {
    let width = content.location.0.saturating_sub(outer.location.0);
    if width <= 0 {
        return Vec::new();
    }
    super::appearance::visual::strip_geometries(outer, content)
        .into_iter()
        .enumerate()
        .map(|(index, geometry)| SceneBorder {
            clip: None,
            id: Id::new(),
            commit: CommitCounter::default(),
            kind: SceneFillKind::Ring,
            fill,
            geometry: Rectangle::new(geometry.location.into(), geometry.size.into()),
            shape: Rectangle::new(outer.location.into(), outer.size.into()),
            content: Rectangle::new(content.location.into(), content.size.into()),
            content_radius: radius,
            outer_radius: None,
            width,
            primary: index == 0,
            output_name: output_name.to_owned(),
            exclusive_output: false,
            snapshot_owner: None,
            special,
        })
        .collect()
}

/// the shadow a degraded fallback draws, with a scene identity of its own
fn fallback_shadow_element(
    outer: LayoutRect,
    content: LayoutRect,
    radius: sweets_config::CornerRadius,
    config: Option<sweets_config::ShadowConfig>,
    fill: BorderFill,
    output_name: &str,
    special: bool,
) -> Option<SceneBorder> {
    let config = config?;
    Some(super::appearance::visual::shadow_fill(
        Id::new(),
        CommitCounter::default(),
        super::appearance::shadow::geometry(outer, content, radius, config),
        config.power().value(),
        fill,
        output_name,
        special,
    ))
}

/// the dim a degraded fallback draws, with a scene identity of its own
fn fallback_dim_element(
    content: LayoutRect,
    dim: super::appearance::opacity::DrawnDim,
    output_name: &str,
    radius: sweets_config::CornerRadius,
    special: bool,
) -> Option<SceneBorder> {
    if dim.is_none() {
        return None;
    }
    let rectangle = Rectangle::new(content.location.into(), content.size.into());
    Some(SceneBorder {
        clip: None,
        id: Id::new(),
        commit: CommitCounter::default(),
        kind: SceneFillKind::Whole,
        fill: BorderFill::solid(smithay::backend::renderer::Color32F::from(dim.channels())),
        geometry: rectangle,
        shape: rectangle,
        content: rectangle,
        content_radius: radius,
        outer_radius: None,
        width: 0,
        primary: true,
        output_name: output_name.to_owned(),
        exclusive_output: false,
        snapshot_owner: None,
        special,
    })
}

fn resolved_corner_radius(
    global: sweets_config::CornerRadius,
    layout: Option<sweets_config::CornerRadius>,
    rule: Option<sweets_config::CornerRadius>,
    square: bool,
    smart_gap: bool,
) -> sweets_config::CornerRadius {
    if square || smart_gap {
        sweets_config::CornerRadius::default()
    } else {
        rule.or(layout).unwrap_or(global)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BorderFill, ResizeOutputOwnership, SceneBlur, SceneBorder, SceneDamage, SceneElement,
        SceneFillKind, SceneRounding, output_owned_animation_visible, project_opening_blur,
        project_window_blur, resolved_corner_radius,
    };
    use crate::layout::LayoutRect;
    use smithay::{backend::renderer::element::Id, utils::Rectangle};
    use std::sync::Arc;
    use sweets_config::CornerRadius;

    #[test]
    fn rule_radius_overrides_layout_and_global_but_edge_to_edge_remains_square() {
        let global = CornerRadius::uniform(12);
        let layout = CornerRadius::uniform(6);
        let rule = CornerRadius::from_corners([2, 4, 6, 8]);

        assert_eq!(
            resolved_corner_radius(global, None, None, false, false),
            global
        );
        assert_eq!(
            resolved_corner_radius(global, Some(layout), None, false, false),
            layout
        );
        assert_eq!(
            resolved_corner_radius(global, Some(layout), Some(rule), false, false),
            rule
        );
        assert!(resolved_corner_radius(global, Some(layout), Some(rule), true, false).is_zero());
        assert!(resolved_corner_radius(global, Some(layout), Some(rule), false, true).is_zero());
        assert!(
            resolved_corner_radius(
                global,
                Some(layout),
                Some(CornerRadius::uniform(0)),
                false,
                false,
            )
            .is_zero()
        );
    }

    #[test]
    fn output_exclusive_animation_elements_never_enter_a_neighbor_scene() {
        let geometry = Rectangle::new((0, 0).into(), (200, 100).into());
        let elements = [
            SceneElement::Damage(SceneDamage {
                id: Id::new(),
                commit: Default::default(),
                geometry,
                output_name: "left".to_owned(),
                exclusive_output: true,
                special: false,
            }),
            SceneElement::Border(SceneBorder {
                clip: None,
                id: Id::new(),
                commit: Default::default(),
                kind: SceneFillKind::Ring,
                fill: BorderFill::solid([1.0, 1.0, 1.0, 1.0].into()),
                geometry,
                shape: geometry,
                content: geometry,
                content_radius: sweets_config::CornerRadius::default(),
                outer_radius: None,
                width: 2,
                primary: true,
                output_name: "left".to_owned(),
                exclusive_output: true,
                snapshot_owner: None,
                special: false,
            }),
            SceneElement::Blur(SceneBlur {
                snapshot_alpha: None,
                snapshot_owner: None,
                id: Id::new(),
                commit: Default::default(),
                geometry,
                radius: sweets_config::CornerRadius::default(),
                regions: None,
                clip: None,
                mode: sweets_config::BlurMode::Optimized,
                strength: sweets_config::BlurStrength::DEFAULT,
                finish: sweets_config::BlurFinish::DEFAULT,
                alpha: 1.0,
                alpha_mask: None,
                output_name: "left".to_owned(),
                exclusive_output: true,
                special: false,
            }),
        ];
        for element in elements {
            assert!(
                element.visible_on_output("left", Rectangle::new((0, 0).into(), (100, 100).into()))
            );
            assert!(
                !element
                    .visible_on_output("right", Rectangle::new((100, 0).into(), (100, 100).into()))
            );
        }
    }

    #[test]
    fn a_seam_crossing_resize_is_owned_by_both_of_its_outputs_for_its_whole_run() {
        let left = Rectangle::new((0, 0).into(), (100, 100).into());
        let right = Rectangle::new((100, 0).into(), (100, 100).into());
        let far = Rectangle::new((200, 0).into(), (100, 100).into());
        // still wholly on the monitor it is leaving.
        let drawn = Rectangle::new((10, 10).into(), (40, 40).into());
        let crossing = ResizeOutputOwnership {
            source: "left".to_owned(),
            pacing_destination: false,
            outputs: super::super::transition::motion::MotionOutputs::Crossing("right".to_owned()),
        };
        assert!(crossing.visible_on(drawn, "left", left));
        assert!(crossing.visible_on(drawn, "right", right));
        // a third monitor the transition does not own never sees it
        assert!(!crossing.visible_on(drawn, "far", far));

        let confined = ResizeOutputOwnership::confined("left".to_owned());
        assert!(confined.is_confined());
        assert!(confined.visible_on(drawn, "left", left));
        assert!(!confined.visible_on(drawn, "right", right));
    }

    #[test]
    fn translated_window_object_remains_owned_by_one_output() {
        let translated = LayoutRect::new((80, 10), (80, 80));
        let left = Rectangle::new((0, 0).into(), (100, 100).into());
        let right = Rectangle::new((100, 0).into(), (100, 100).into());
        assert!(output_owned_animation_visible(
            "left", "left", translated, None, left
        ));
        assert!(!output_owned_animation_visible(
            "left", "right", translated, None, right
        ));
    }

    #[test]
    fn opening_blur_uses_the_same_uniform_centered_projection() {
        let geometry = Rectangle::new((10, 10).into(), (180, 80).into());
        let mut effect = SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry,
            radius: CornerRadius::uniform(20),
            regions: Some(Arc::new(vec![Rectangle::new(
                (10, 10).into(),
                (20, 20).into(),
            )])),
            clip: Some(SceneRounding {
                geometry,
                radius: CornerRadius::uniform(20),
            }),
            mode: sweets_config::BlurMode::Optimized,
            strength: sweets_config::BlurStrength::DEFAULT,
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 0.5,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        project_opening_blur(&mut effect, LayoutRect::new((0, 0), (200, 100)), 0.5);
        assert_eq!(
            effect.geometry,
            Rectangle::new((55, 30).into(), (90, 40).into())
        );
        assert_eq!(effect.radius, CornerRadius::uniform(10));
        assert_eq!(
            effect.regions.as_ref().map(Arc::as_ref),
            Some(&vec![Rectangle::new((55, 30).into(), (10, 10).into())])
        );
        assert_eq!(
            effect.clip.map(|clip| (clip.geometry, clip.radius)),
            Some((
                Rectangle::new((55, 30).into(), (90, 40).into()),
                CornerRadius::uniform(10),
            ))
        );
    }

    #[test]
    fn sliding_blur_translates_without_changing_shape() {
        let geometry = Rectangle::new((10, 10).into(), (180, 80).into());
        let mut effect = SceneBlur {
            snapshot_alpha: None,
            snapshot_owner: None,
            id: Id::new(),
            commit: Default::default(),
            geometry,
            radius: CornerRadius::uniform(20),
            regions: Some(Arc::new(vec![Rectangle::new(
                (10, 10).into(),
                (20, 20).into(),
            )])),
            clip: Some(SceneRounding {
                geometry,
                radius: CornerRadius::uniform(20),
            }),
            mode: sweets_config::BlurMode::Optimized,
            strength: sweets_config::BlurStrength::DEFAULT,
            finish: sweets_config::BlurFinish::DEFAULT,
            alpha: 0.5,
            alpha_mask: None,
            output_name: "test".to_owned(),
            exclusive_output: false,
            special: false,
        };
        project_window_blur(
            &mut effect,
            LayoutRect::new((0, 0), (200, 100)),
            1.0,
            (-24, 12),
        );
        assert_eq!(
            effect.geometry,
            Rectangle::new((-14, 22).into(), (180, 80).into())
        );
        assert_eq!(effect.radius, CornerRadius::uniform(20));
        assert_eq!(
            effect.regions.as_ref().map(Arc::as_ref),
            Some(&vec![Rectangle::new((-14, 22).into(), (20, 20).into())])
        );
        assert_eq!(
            effect.clip.map(|clip| (clip.geometry, clip.radius)),
            Some((
                Rectangle::new((-14, 22).into(), (180, 80).into()),
                CornerRadius::uniform(20),
            ))
        );
    }
}
