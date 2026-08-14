use std::sync::Arc;

use smithay::{
    backend::renderer::{
        Color32F,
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
    appearance::PresentedAppearance,
    effect::{popup_blur_alpha, popup_blur_element},
    visual::ViewBlurParameters,
};
use crate::animation::{
    AnimationFamily, AnimationFrameSet, AnimationProjection, AnimationTarget, NaturalPixelAnchor,
    disjoint_reveal,
};
use crate::{desktop::ViewId, layout::LayoutRect};

mod output;
pub(crate) use output::SurfaceOutputAssignment;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SurfaceDamagePolicy {
    #[default]
    Tracked,
    FullOnFractionalScale,
}

#[derive(Clone)]
pub(crate) struct SceneSurface {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
    pub(crate) visibility: Option<Rectangle<i32, Logical>>,
    pub(crate) output_name: String,
    pub(crate) snapshot_owner: Option<crate::desktop::ViewId>,
    pub(crate) damage_policy: SurfaceDamagePolicy,
    pub(crate) rounding: Option<SceneRounding>,
    pub(crate) opacity: f32,
    pub(crate) visual_scale: Option<SceneScale>,
    pub(crate) protocol_blur: Option<SceneProtocolBlur>,
    pub(crate) optimized_blur_source: bool,
    pub(crate) special: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SceneScale {
    pub(crate) origin: Point<f64, Logical>,
    pub(crate) factor: f64,
}

impl SceneScale {
    pub(crate) fn project_rect(
        self,
        rectangle: Rectangle<i32, Logical>,
    ) -> Option<Rectangle<i32, Logical>> {
        let map = |value: i32, origin: f64| {
            checked_round(origin + (f64::from(value) - origin) * self.factor)
        };
        let left = map(rectangle.loc.x, self.origin.x)?;
        let top = map(rectangle.loc.y, self.origin.y)?;
        let right = map(
            rectangle.loc.x.saturating_add(rectangle.size.w),
            self.origin.x,
        )?;
        let bottom = map(
            rectangle.loc.y.saturating_add(rectangle.size.h),
            self.origin.y,
        )?;
        Some(Rectangle::new(
            (left, top).into(),
            (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SceneProtocolBlur {
    pub(crate) mode: sweets_config::BlurMode,
    pub(crate) strength: sweets_config::BlurStrength,
    pub(crate) noise: sweets_config::BlurNoise,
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
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) radius: sweets_config::CornerRadius,
    pub(crate) regions: Option<Arc<Vec<Rectangle<i32, Logical>>>>,
    pub(crate) clip: Option<SceneRounding>,
    pub(crate) mode: sweets_config::BlurMode,
    pub(crate) strength: sweets_config::BlurStrength,
    pub(crate) noise: sweets_config::BlurNoise,
    pub(crate) alpha: f32,
    pub(crate) alpha_mask: Option<SceneBlurAlphaMask>,
    pub(crate) output_name: String,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) struct SceneBlurAlphaMask {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) threshold: sweets_config::BlurIgnoreAlpha,
}

impl SceneSurface {
    pub(crate) fn visible_on_output(
        &self,
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        self.visibility
            .or(self.clip)
            .map_or(self.output_name == output_name, |geometry| {
                geometry.overlaps(output_geometry)
            })
    }

    pub(crate) fn has_protocol_blur(&self) -> bool {
        self.protocol_blur.is_some() && crate::protocol::surface_tree_has_blur(&self.surface)
    }
}

#[derive(Clone)]
pub(crate) struct SceneBorder {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) color: Color32F,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) shape: Rectangle<i32, Logical>,
    pub(crate) content_radius: sweets_config::CornerRadius,
    pub(crate) width: i32,
    pub(crate) primary: bool,
    pub(crate) output_name: String,
    pub(crate) snapshot_owner: Option<crate::desktop::ViewId>,
    pub(crate) special: bool,
    pub(crate) opacity: f32,
}

#[derive(Clone)]
pub(crate) struct SceneDamage {
    pub(crate) id: Id,
    pub(crate) commit: CommitCounter,
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) output_name: String,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) struct SceneSolid {
    pub(crate) buffer: SolidColorBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) output_name: String,
}

#[derive(Clone)]
pub(crate) struct SceneMemory {
    pub(crate) buffer: MemoryRenderBuffer,
    pub(crate) location: Point<i32, Logical>,
    pub(crate) output_name: String,
}

#[derive(Clone)]
pub(crate) struct SceneSnapshot {
    pub(crate) view_id: crate::desktop::ViewId,
    pub(crate) output_name: String,
    pub(crate) source_output_name: String,
    pub(crate) source_output_origin: Point<i32, Logical>,
    pub(crate) transition: Option<crate::animation::TransitionId>,
    pub(crate) source_transition: Option<crate::animation::TransitionId>,
    pub(crate) failure_group: Option<crate::animation::TransitionId>,
    pub(crate) translation: Point<i32, Logical>,
    pub(crate) clip: Option<Rectangle<i32, Logical>>,
    pub(crate) include_border: bool,
    pub(crate) border_color: Color32F,
    pub(crate) opacity: f32,
    pub(crate) special: bool,
}

#[derive(Clone)]
pub(crate) enum SceneElement {
    Surface(SceneSurface),
    Blur(SceneBlur),
    Border(SceneBorder),
    Solid(SceneSolid),
    Memory(SceneMemory),
    Snapshot(SceneSnapshot),
    Damage(SceneDamage),
    Animated(SceneAnimation),
}

#[derive(Clone)]
pub(crate) struct SceneAnimation {
    pub(crate) base: Box<SceneElement>,
    pub(crate) projections: Vec<(String, AnimationProjection)>,
    pub(crate) role: SceneAnimationRole,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum SceneAnimationRole {
    #[default]
    Automatic,
    ResizeSource,
    ResizeTarget,
    Popup,
}

impl SceneAnimation {
    pub(crate) fn projection(&self, output_name: &str) -> Option<AnimationProjection> {
        self.projections
            .iter()
            .find_map(|(name, projection)| (name == output_name).then_some(*projection))
    }

    fn stable_target(&self) -> Option<SceneElement> {
        matches!(
            self.role,
            SceneAnimationRole::ResizeTarget | SceneAnimationRole::Popup
        )
        .then(|| self.base.as_ref().clone())
    }

    fn projected_or_stable(&self, output_name: &str) -> Option<SceneElement> {
        match self.projection(output_name) {
            Some(projection) => self.base.projected(projection, output_name, self.role),
            None => self.stable_target(),
        }
    }
}

impl SceneElement {
    pub(crate) fn snapshot_owner(&self) -> Option<ViewId> {
        match self {
            Self::Surface(surface) => surface.snapshot_owner,
            Self::Border(border) => border.snapshot_owner,
            Self::Animated(animated) => animated.base.snapshot_owner(),
            Self::Blur(_)
            | Self::Solid(_)
            | Self::Memory(_)
            | Self::Snapshot(_)
            | Self::Damage(_) => None,
        }
    }

    pub(crate) fn output_name(&self) -> &str {
        match self {
            Self::Surface(surface) => &surface.output_name,
            Self::Blur(blur) => &blur.output_name,
            Self::Border(border) => &border.output_name,
            Self::Solid(solid) => &solid.output_name,
            Self::Memory(memory) => &memory.output_name,
            Self::Snapshot(snapshot) => &snapshot.output_name,
            Self::Damage(damage) => &damage.output_name,
            Self::Animated(animated) => animated.base.output_name(),
        }
    }

    pub(crate) fn visible_on_output(
        &self,
        output_name: &str,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        if let Self::Animated(animated) = self {
            return animated
                .projected_or_stable(output_name)
                .is_some_and(|element| element.visible_on_output(output_name, output_geometry));
        }
        match self {
            Self::Surface(surface) => surface.visible_on_output(output_name, output_geometry),
            Self::Blur(blur) => blur.geometry.overlaps(output_geometry),
            Self::Border(border) => {
                let geometry = if border.primary && !border.content_radius.is_zero() {
                    border.shape
                } else {
                    border.geometry
                };
                geometry.overlaps(output_geometry)
            }
            Self::Solid(solid) => solid.output_name == output_name,
            Self::Memory(memory) => memory.output_name == output_name,
            Self::Snapshot(snapshot) => snapshot
                .clip
                .map_or(snapshot.output_name == output_name, |clip| {
                    clip.overlaps(output_geometry)
                }),
            Self::Damage(damage) => damage.geometry.overlaps(output_geometry),
            Self::Animated(_) => unreachable!(),
        }
    }

    pub(crate) fn is_special(&self) -> bool {
        match self {
            Self::Surface(surface) => surface.special,
            Self::Blur(blur) => blur.special,
            Self::Border(border) => border.special,
            Self::Solid(_) => false,
            Self::Memory(_) => false,
            Self::Snapshot(snapshot) => snapshot.special,
            Self::Damage(damage) => damage.special,
            Self::Animated(animated) => animated.base.is_special(),
        }
    }

    pub(crate) fn has_framebuffer_effect(&self) -> bool {
        match self {
            Self::Blur(_) => true,
            Self::Surface(surface) => surface.has_protocol_blur(),
            Self::Animated(_) => true,
            _ => false,
        }
    }

    pub(crate) fn with_animation(self, projections: Vec<(String, AnimationProjection)>) -> Self {
        if projections.is_empty() {
            self
        } else {
            Self::Animated(SceneAnimation {
                base: Box::new(self),
                projections,
                role: SceneAnimationRole::Automatic,
            })
        }
    }

    pub(crate) fn with_animation_role(
        self,
        projections: Vec<(String, AnimationProjection)>,
        role: SceneAnimationRole,
    ) -> Self {
        if projections.is_empty() {
            self
        } else {
            Self::Animated(SceneAnimation {
                base: Box::new(self),
                projections,
                role,
            })
        }
    }

    pub(crate) fn projected_for_output(&self, output_name: &str) -> Option<Self> {
        self.projected_for_output_with_failed_snapshots(output_name, &[])
    }

    pub(crate) fn projected_for_output_with_failed_snapshots(
        &self,
        output_name: &str,
        failed: &[crate::animation::TransitionId],
    ) -> Option<Self> {
        match self {
            Self::Animated(animated) => {
                let Some(mut projection) = animated.projection(output_name) else {
                    // Outputs advance independently. Once one output has
                    // submitted its endpoint, AnimationState removes only
                    // that projection while the shared transition remains for
                    // other outputs. Target-side elements must use their
                    // stable destination during that interval; visual-only
                    // resize sources and close owners remain absent.
                    return animated.stable_target();
                };
                if failed.contains(&projection.transition) {
                    match projection.family {
                        AnimationFamily::Close => return None,
                        AnimationFamily::Resize => {
                            projection.geometry = projection.destination;
                            projection.content_geometry = projection.destination_content;
                            projection.progress = 1.0;
                            projection.done = true;
                        }
                        AnimationFamily::Open | AnimationFamily::Move => {}
                    }
                }
                animated
                    .base
                    .projected(projection, output_name, animated.role)
            }
            _ => Some(self.clone()),
        }
    }

    fn projected(
        &self,
        projection: AnimationProjection,
        output_name: &str,
        role: SceneAnimationRole,
    ) -> Option<Self> {
        match projection.family {
            AnimationFamily::Open => {
                return self.projected_open(projection, output_name, role);
            }
            AnimationFamily::Resize => {
                return self.projected_resize(projection, output_name, role);
            }
            AnimationFamily::Close | AnimationFamily::Move => {}
        }
        let offset = projection.offset();
        let offset =
            Point::<i32, Logical>::from((checked_round(offset.x)?, checked_round(offset.y)?));
        let clip = projection.clip.and_then(geometry_rectangle);
        let opacity = projection.opacity as f32;
        let mut projected = self.clone();
        match &mut projected {
            Self::Surface(surface) => {
                surface.location += offset;
                surface.clip = translate_optional(surface.clip, offset);
                surface.clip = match (surface.clip, clip) {
                    (Some(current), Some(animation_clip)) => {
                        Some(current.intersection(animation_clip)?)
                    }
                    (None, Some(animation_clip)) => Some(animation_clip),
                    (current, None) => current,
                };
                surface.visibility = translate_optional(surface.visibility, offset);
                if let Some(rounding) = &mut surface.rounding {
                    rounding.geometry.loc += offset;
                }
                surface.opacity *= opacity;
                if let Some(blur) = &mut surface.protocol_blur {
                    blur.alpha *= opacity;
                }
                surface.output_name = output_name.to_owned();
            }
            Self::Blur(blur) => {
                blur.geometry.loc += offset;
                if let Some(regions) = &mut blur.regions {
                    let translated = regions
                        .iter()
                        .copied()
                        .map(|mut region| {
                            region.loc += offset;
                            region
                        })
                        .collect();
                    *regions = std::sync::Arc::new(translated);
                }
                if let Some(rounding) = &mut blur.clip {
                    rounding.geometry.loc += offset;
                }
                if let Some(mask) = &mut blur.alpha_mask {
                    mask.location += offset;
                }
                blur.alpha *= opacity;
                blur.output_name = output_name.to_owned();
            }
            Self::Border(border) => {
                border.geometry.loc += offset;
                border.shape.loc += offset;
                border.opacity *= opacity;
                border.output_name = output_name.to_owned();
            }
            Self::Solid(solid) => {
                solid.location += offset;
                solid.output_name = output_name.to_owned();
            }
            Self::Memory(memory) => {
                memory.location += offset;
                memory.output_name = output_name.to_owned();
            }
            Self::Snapshot(snapshot) => {
                snapshot.opacity *= opacity;
                snapshot.output_name = output_name.to_owned();
                if projection.family == AnimationFamily::Close {
                    snapshot.failure_group = Some(projection.transition);
                    snapshot.transition.get_or_insert(projection.transition);
                }
            }
            Self::Damage(damage) => {
                damage.geometry.loc += offset;
                damage.output_name = output_name.to_owned();
            }
            Self::Animated(_) => return None,
        }
        Some(projected)
    }

    fn projected_open(
        &self,
        projection: AnimationProjection,
        output_name: &str,
        role: SceneAnimationRole,
    ) -> Option<Self> {
        let current_outer = geometry_rectangle(projection.geometry)?;
        let destination_outer = geometry_rectangle(projection.destination)?;
        let current_content = geometry_rectangle(projection.content_geometry)?;
        let destination_content = geometry_rectangle(projection.destination_content)?;
        let opacity = projection.opacity as f32;
        if opacity <= f32::EPSILON && !matches!(self, Self::Damage(_)) {
            return None;
        }
        let factor = projection.geometry.size.width / projection.destination.size.width;
        let scaled = (factor - 1.0).abs() > f64::EPSILON;
        let origin = Point::from((
            projection.destination.location.x + projection.destination.size.width / 2.0,
            projection.destination.location.y + projection.destination.size.height / 2.0,
        ));
        let mut projected = self.clone();
        match &mut projected {
            Self::Surface(_) | Self::Blur(_) if role == SceneAnimationRole::Popup && scaled => {
                // Popups are separate protocol trees and are not part of the
                // managed root's bounded opening visual. Reveal them at the
                // stable target rather than applying a partial transform.
                if !projection.done {
                    return None;
                }
            }
            Self::Surface(surface) if role == SceneAnimationRole::Popup => {
                surface.opacity *= opacity;
                if let Some(blur) = &mut surface.protocol_blur {
                    blur.alpha *= opacity;
                }
                surface.output_name = output_name.to_owned();
            }
            Self::Blur(blur) if role == SceneAnimationRole::Popup => {
                blur.alpha *= opacity;
                blur.output_name = output_name.to_owned();
            }
            Self::Surface(surface) => {
                surface.clip = Some(
                    surface
                        .clip
                        .unwrap_or(destination_content)
                        .intersection(current_content)?,
                );
                if projection.progress < 1.0 {
                    surface.snapshot_owner = None;
                }
                if let Some(rounding) = &mut surface.rounding {
                    rounding.geometry = current_content;
                    rounding.radius = scale_corner_radius(rounding.radius, factor);
                }
                surface.opacity *= opacity;
                if let Some(blur) = &mut surface.protocol_blur {
                    // This alpha is the owner multiplier. The sampled
                    // backdrop itself remains independent and is not faded a
                    // second time.
                    blur.alpha *= opacity;
                    blur.radius = scale_corner_radius(blur.radius, factor);
                }
                surface.visual_scale = scaled.then_some(SceneScale { origin, factor });
                surface.output_name = output_name.to_owned();
            }
            Self::Blur(blur) => {
                blur.geometry = map_resize_rect(blur.geometry, destination_outer, current_outer)?;
                if let Some(regions) = &mut blur.regions {
                    *regions = Arc::new(
                        regions
                            .iter()
                            .copied()
                            .filter_map(|region| {
                                map_resize_rect(region, destination_outer, current_outer)
                            })
                            .collect(),
                    );
                }
                if let Some(rounding) = &mut blur.clip {
                    rounding.geometry =
                        map_resize_rect(rounding.geometry, destination_outer, current_outer)?;
                    rounding.radius = scale_corner_radius(rounding.radius, factor);
                }
                if let Some(mask) = &mut blur.alpha_mask {
                    mask.location =
                        map_resize_point(mask.location, destination_outer, current_outer)?;
                }
                blur.radius = scale_corner_radius(blur.radius, factor);
                blur.alpha *= opacity;
                blur.output_name = output_name.to_owned();
            }
            Self::Border(border) => {
                border.geometry =
                    map_resize_rect(border.geometry, destination_outer, current_outer)?;
                border.shape = map_resize_rect(border.shape, destination_outer, current_outer)?;
                border.content_radius = scale_corner_radius(border.content_radius, factor);
                border.width = checked_round(f64::from(border.width) * factor)?.max(0);
                border.opacity *= opacity;
                border.output_name = output_name.to_owned();
            }
            Self::Damage(damage) => {
                damage.geometry = current_outer.merge(destination_outer);
                damage.output_name = output_name.to_owned();
            }
            Self::Snapshot(_) | Self::Solid(_) | Self::Memory(_) | Self::Animated(_) => {
                return None;
            }
        }
        Some(projected)
    }

    fn projected_resize(
        &self,
        projection: AnimationProjection,
        output_name: &str,
        role: SceneAnimationRole,
    ) -> Option<Self> {
        let current_outer = geometry_rectangle(projection.geometry)?;
        let source_outer = geometry_rectangle(projection.source)?;
        let destination_outer = geometry_rectangle(projection.destination)?;
        let current_content = geometry_rectangle(projection.content_geometry)?;
        let destination_content = geometry_rectangle(projection.destination_content)?;
        let anchor = NaturalPixelAnchor::between(projection.source, projection.destination);
        let content_anchor =
            NaturalPixelAnchor::between(projection.source_content, projection.destination_content);
        let (source_reveal, target_reveal) = disjoint_reveal(
            projection.content_geometry,
            projection.progress,
            projection.source_content,
            projection.destination_content,
            content_anchor,
        )
        .ok()?;
        let source_reveal = source_reveal.and_then(geometry_rectangle);
        let target_reveal = target_reveal.and_then(geometry_rectangle);
        let opacity = projection.opacity as f32;
        let mut projected = self.clone();
        match &mut projected {
            Self::Snapshot(snapshot) if role == SceneAnimationRole::ResizeSource => {
                let reveal = source_reveal?;
                let placement = anchor
                    .place(projection.source.size, projection.geometry)
                    .ok()?;
                let placement = geometry_rectangle(placement.geometry)?;
                snapshot.translation = placement.loc - source_outer.loc;
                snapshot.clip = Some(reveal.intersection(current_content)?);
                snapshot.output_name = output_name.to_owned();
                snapshot.transition = Some(projection.transition);
                snapshot.opacity *= opacity;
            }
            Self::Surface(surface) if role == SceneAnimationRole::Popup => {
                let offset = current_content.loc - destination_content.loc;
                surface.location += offset;
                surface.clip = translate_optional(surface.clip, offset);
                surface.visibility = translate_optional(surface.visibility, offset);
                if let Some(rounding) = &mut surface.rounding {
                    rounding.geometry.loc += offset;
                }
                surface.opacity *= opacity;
                if let Some(blur) = &mut surface.protocol_blur {
                    blur.alpha *= opacity;
                }
                surface.output_name = output_name.to_owned();
            }
            Self::Surface(surface) => {
                let reveal = target_reveal?;
                let placement = content_anchor
                    .place(
                        projection.destination_content.size,
                        projection.content_geometry,
                    )
                    .ok()?;
                let placement = geometry_rectangle(placement.geometry)?;
                let offset = placement.loc - destination_content.loc;
                surface.location += offset;
                // The immutable frozen source remains the interruption lineage.
                // Refresh the ordinary entry with the disjoint live reveal as
                // well so a close can retain the exact submitted two-layer
                // resize presentation without reading the disappearing client.
                let translated_clip =
                    translate_optional(Some(surface.clip.unwrap_or(destination_content)), offset)?;
                surface.clip = Some(
                    translated_clip
                        .intersection(current_content)?
                        .intersection(reveal)?,
                );
                surface.visibility = translate_optional(surface.visibility, offset);
                if let Some(rounding) = &mut surface.rounding {
                    rounding.geometry = current_content;
                }
                surface.opacity *= opacity;
                if let Some(blur) = &mut surface.protocol_blur {
                    blur.alpha *= opacity;
                }
                surface.output_name = output_name.to_owned();
            }
            Self::Blur(blur) if role == SceneAnimationRole::Popup => {
                let offset = current_content.loc - destination_content.loc;
                blur.geometry.loc += offset;
                if let Some(regions) = &mut blur.regions {
                    *regions = Arc::new(
                        regions
                            .iter()
                            .copied()
                            .map(|mut region| {
                                region.loc += offset;
                                region
                            })
                            .collect(),
                    );
                }
                if let Some(rounding) = &mut blur.clip {
                    rounding.geometry.loc += offset;
                }
                if let Some(mask) = &mut blur.alpha_mask {
                    mask.location += offset;
                }
                blur.alpha *= opacity;
                blur.output_name = output_name.to_owned();
            }
            Self::Blur(blur) => {
                blur.geometry = map_resize_rect(blur.geometry, destination_outer, current_outer)?;
                if let Some(regions) = &mut blur.regions {
                    *regions = Arc::new(
                        regions
                            .iter()
                            .copied()
                            .filter_map(|region| {
                                map_resize_rect(region, destination_outer, current_outer)
                            })
                            .collect(),
                    );
                }
                if let Some(rounding) = &mut blur.clip {
                    rounding.geometry =
                        map_resize_rect(rounding.geometry, destination_outer, current_outer)?;
                }
                if let Some(mask) = &mut blur.alpha_mask {
                    mask.location =
                        map_resize_point(mask.location, destination_outer, current_outer)?;
                }
                blur.alpha *= opacity;
                blur.output_name = output_name.to_owned();
            }
            Self::Border(border) => {
                if projection.progress == 0.0 {
                    return None;
                }
                border.geometry =
                    map_resize_rect(border.geometry, destination_outer, current_outer)?;
                border.shape = map_resize_rect(border.shape, destination_outer, current_outer)?;
                border.opacity *= opacity;
                border.output_name = output_name.to_owned();
            }
            Self::Damage(damage) => {
                damage.geometry = current_outer.merge(source_outer).merge(destination_outer);
                damage.output_name = output_name.to_owned();
            }
            Self::Snapshot(_) => return None,
            Self::Solid(_) | Self::Memory(_) | Self::Animated(_) => return None,
        }
        Some(projected)
    }
}

fn map_resize_rect(
    rectangle: Rectangle<i32, Logical>,
    destination: Rectangle<i32, Logical>,
    current: Rectangle<i32, Logical>,
) -> Option<Rectangle<i32, Logical>> {
    let left = map_axis(
        rectangle.loc.x,
        destination.loc.x,
        destination.size.w,
        current.loc.x,
        current.size.w,
    )?;
    let top = map_axis(
        rectangle.loc.y,
        destination.loc.y,
        destination.size.h,
        current.loc.y,
        current.size.h,
    )?;
    let right = map_axis(
        rectangle.loc.x.saturating_add(rectangle.size.w),
        destination.loc.x,
        destination.size.w,
        current.loc.x,
        current.size.w,
    )?;
    let bottom = map_axis(
        rectangle.loc.y.saturating_add(rectangle.size.h),
        destination.loc.y,
        destination.size.h,
        current.loc.y,
        current.size.h,
    )?;
    Some(Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    ))
}

fn map_resize_point(
    point: Point<i32, Logical>,
    destination: Rectangle<i32, Logical>,
    current: Rectangle<i32, Logical>,
) -> Option<Point<i32, Logical>> {
    Some(
        (
            map_axis(
                point.x,
                destination.loc.x,
                destination.size.w,
                current.loc.x,
                current.size.w,
            )?,
            map_axis(
                point.y,
                destination.loc.y,
                destination.size.h,
                current.loc.y,
                current.size.h,
            )?,
        )
            .into(),
    )
}

fn map_axis(value: i32, from: i32, from_size: i32, to: i32, to_size: i32) -> Option<i32> {
    if from_size <= 0 || to_size < 0 {
        return None;
    }
    let normalized = f64::from(value.saturating_sub(from)) / f64::from(from_size);
    checked_round(f64::from(to) + normalized * f64::from(to_size))
}

fn checked_round(value: f64) -> Option<i32> {
    let rounded = value.round();
    (rounded >= f64::from(i32::MIN) && rounded <= f64::from(i32::MAX)).then_some(rounded as i32)
}

fn scale_corner_radius(
    radius: sweets_config::CornerRadius,
    factor: f64,
) -> sweets_config::CornerRadius {
    sweets_config::CornerRadius::from_corners(radius.corners().map(|value| {
        (f64::from(value) * factor)
            .round()
            .clamp(0.0, f64::from(u16::MAX)) as u16
    }))
}

fn geometry_rectangle(geometry: crate::animation::GeometryRect) -> Option<Rectangle<i32, Logical>> {
    let rectangle = crate::animation::round_rect(geometry).ok()?;
    Some(Rectangle::new(
        (rectangle.location.x, rectangle.location.y).into(),
        (rectangle.size.width, rectangle.size.height).into(),
    ))
}

fn translate_optional(
    geometry: Option<Rectangle<i32, Logical>>,
    offset: Point<i32, Logical>,
) -> Option<Rectangle<i32, Logical>> {
    geometry.map(|mut geometry| {
        geometry.loc += offset;
        geometry
    })
}

pub(crate) struct PointerTarget {
    pub(crate) surface: Option<WlSurface>,
    pub(crate) location: Point<f64, Logical>,
    pub(crate) focus_surface: WlSurface,
}

impl ShellState {
    pub(crate) fn special_workspace_presented_at(&self, point: Point<f64, Logical>) -> bool {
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

    pub(crate) fn special_dim_element(&self) -> Option<SceneElement> {
        let (output_name, bounds) = self.presented_special_output()?;
        Some(SceneElement::Border(SceneBorder {
            id: self.special_dim_id.clone(),
            commit: self.special_dim_commit,
            color: self.special_dim,
            geometry: Rectangle::new(bounds.location.into(), bounds.size.into()),
            output_name: output_name.to_owned(),
            snapshot_owner: None,
            shape: Rectangle::new(bounds.location.into(), bounds.size.into()),
            content_radius: sweets_config::CornerRadius::default(),
            width: 0,
            primary: true,
            special: false,
            opacity: 1.0,
        }))
    }

    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        let mut scene = self.unmanaged_x11_scene_surfaces();
        scene.extend(
            self.presentation_order()
                .filter_map(|id| {
                    let view = self.views.iter().find(|view| view.id() == id)?;
                    let (_, content) = self.presented_target(id)?;
                    let appearance = self.presented_appearance(view);
                    let radius = appearance.corner_radius();
                    let output_name = self.presented_output_name(id)?.to_owned();
                    let root = view.root_surface().clone();
                    let mut surfaces = PopupManager::popups_for_surface(&root)
                        .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                        .map(|(popup, offset)| {
                            let (opacity, protocol_blur) = match &popup {
                                PopupKind::Xdg(_) => (
                                    appearance.popup_opacity(),
                                    self.protocol_blur_for_popup(appearance),
                                ),
                                _ => (1.0, self.protocol_blur_for_appearance(appearance)),
                            };
                            SceneSurface {
                                surface: popup.wl_surface().clone(),
                                location: Point::from(content.location) + offset
                                    - popup.geometry().loc,
                                clip: None,
                                visibility: Some(Rectangle::new(
                                    Point::from(content.location) + offset,
                                    popup.geometry().size,
                                )),
                                output_name: output_name.clone(),
                                snapshot_owner: None,
                                damage_policy: SurfaceDamagePolicy::Tracked,
                                rounding: None,
                                opacity,
                                visual_scale: None,
                                protocol_blur,
                                optimized_blur_source: false,
                                special: self.presented_is_special(id),
                            }
                        })
                        .collect::<Vec<_>>();
                    surfaces.push(SceneSurface {
                        surface: root,
                        location: view.surface_location(content),
                        clip: Some(Rectangle::new(content.location.into(), content.size.into())),
                        visibility: None,
                        output_name,
                        snapshot_owner: Some(id),
                        damage_policy: if view.is_x11() {
                            SurfaceDamagePolicy::FullOnFractionalScale
                        } else {
                            SurfaceDamagePolicy::Tracked
                        },
                        rounding: self.scene_rounding(radius, content),
                        opacity: appearance.opacity(),
                        visual_scale: None,
                        protocol_blur: self.protocol_blur_for_appearance(appearance),
                        optimized_blur_source: false,
                        special: self.presented_is_special(id),
                    });
                    Some(surfaces)
                })
                .flatten()
                .collect::<Vec<_>>(),
        );
        scene
    }

    pub(crate) fn scene_elements(&mut self, frames: &AnimationFrameSet) -> Vec<SceneElement> {
        self.closing_presentations.retain(|closing| {
            closing.is_waiting()
                || !self
                    .animations
                    .projections(closing.target(), frames)
                    .is_empty()
        });
        let ids = self.presentation_order().collect::<Vec<_>>();
        let visually_focused = self.visually_focused_view();
        let mut elements = self
            .unmanaged_x11_scene_surfaces()
            .into_iter()
            .map(SceneElement::Surface)
            .collect::<Vec<_>>();
        elements.extend(self.closing_presentations.iter().flat_map(|closing| {
            let projections = self.animations.projections(closing.target(), frames);
            let mut elements = closing
                .snapshots
                .iter()
                .cloned()
                .map(SceneElement::Snapshot)
                .map(|snapshot| snapshot.with_animation(projections.clone()))
                .collect::<Vec<_>>();
            elements.extend(
                closing
                    .effects
                    .iter()
                    .cloned()
                    .map(SceneElement::Blur)
                    .map(|effect| effect.with_animation(projections.clone())),
            );
            elements
        }));
        for id in ids {
            // The blocked NULL-buffer commit leaves the closing surface's last buffer live.
            // Its renderer-owned snapshot replaces that buffer during the hold; drawing both
            // would composite translucent clients twice in the same slot.
            if self
                .closing_presentations
                .iter()
                .any(|closing| closing.view_id == id)
            {
                continue;
            }
            let Some(index) = self.views.iter().position(|view| view.id() == id) else {
                continue;
            };
            let Some((outer, content)) = self.presented_target(id) else {
                continue;
            };
            let Some(output_name) = self.presented_output_name(id).map(str::to_owned) else {
                continue;
            };
            let appearance = self.presented_appearance(&self.views[index]);
            let radius = appearance.corner_radius();
            // Texture handles are retained for every presented managed root so
            // a later resize handoff can freeze the exact submitted source
            // without inserting a renderer round trip before the mutation.
            // The cache is bounded by the managed-view and output limits and
            // allocates no additional client-sized texture for pure moves.
            let snapshot_owner = Some(id);
            let root = self.views[index].root_surface().clone();
            let special = self.presented_is_special(id);
            let mut projections = self
                .animations
                .projections(AnimationTarget::View(id), frames);
            if projections.is_empty()
                && let Some(hold) = self.resize_transactions.animation_hold(id)
            {
                projections.extend_from_slice(hold);
            }
            for (popup, offset) in PopupManager::popups_for_surface(&root)
                .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
            {
                let is_xdg = matches!(&popup, PopupKind::Xdg(_));
                let (opacity, protocol_blur) = if is_xdg {
                    (
                        appearance.popup_opacity(),
                        self.protocol_blur_for_popup(appearance),
                    )
                } else {
                    (1.0, self.protocol_blur_for_appearance(appearance))
                };
                let geometry = Rectangle::new(
                    Point::from(content.location) + offset,
                    popup.geometry().size,
                );
                elements.push(
                    SceneElement::Surface(SceneSurface {
                        surface: popup.wl_surface().clone(),
                        location: Point::from(content.location) + offset - popup.geometry().loc,
                        clip: None,
                        visibility: Some(geometry),
                        output_name: output_name.clone(),
                        snapshot_owner: None,
                        damage_policy: SurfaceDamagePolicy::Tracked,
                        rounding: None,
                        opacity,
                        visual_scale: None,
                        protocol_blur,
                        optimized_blur_source: false,
                        special,
                    })
                    .with_animation_role(projections.clone(), SceneAnimationRole::Popup),
                );
                if is_xdg {
                    let forced = appearance.forced_popup_blur()
                        && !crate::protocol::surface_tree_has_blur(popup.wl_surface());
                    let blur = popup_blur_element(
                        popup.wl_surface(),
                        forced
                            .then(|| self.protocol_blur_for_popup(appearance))
                            .flatten(),
                        geometry,
                        &output_name,
                        special,
                    );
                    if let Some(blur) = blur {
                        elements.push(
                            SceneElement::Blur(blur).with_animation_role(
                                projections.clone(),
                                SceneAnimationRole::Popup,
                            ),
                        );
                    }
                }
            }
            if projections
                .first()
                .is_some_and(|(_, projection)| projection.family == AnimationFamily::Resize)
            {
                let source_output_name = self
                    .animations
                    .ownership(AnimationTarget::View(id))
                    .map_or_else(
                        || output_name.clone(),
                        |ownership| ownership.source_output.clone(),
                    );
                let source_output_origin = self
                    .desktop
                    .output_bounds(&source_output_name)
                    .map_or(Point::from((0, 0)), |bounds| bounds.location.into());
                let source_transition = self
                    .animations
                    .ownership(AnimationTarget::View(id))
                    .and_then(|ownership| ownership.snapshot_source);
                elements.push(
                    SceneElement::Snapshot(SceneSnapshot {
                        view_id: id,
                        output_name: output_name.clone(),
                        source_output_name,
                        source_output_origin,
                        transition: None,
                        source_transition,
                        failure_group: None,
                        translation: Point::from((0, 0)),
                        clip: None,
                        include_border: false,
                        border_color: self.border_color(id, visually_focused).as_f32().into(),
                        opacity: appearance.opacity(),
                        special,
                    })
                    .with_animation_role(projections.clone(), SceneAnimationRole::ResizeSource),
                );
            }
            elements.push(
                SceneElement::Surface(SceneSurface {
                    surface: root,
                    location: self.views[index].surface_location(content),
                    clip: Some(Rectangle::new(content.location.into(), content.size.into())),
                    visibility: None,
                    output_name: output_name.clone(),
                    snapshot_owner,
                    damage_policy: if self.views[index].is_x11() {
                        SurfaceDamagePolicy::FullOnFractionalScale
                    } else {
                        SurfaceDamagePolicy::Tracked
                    },
                    rounding: self.scene_rounding(radius, content),
                    opacity: appearance.opacity(),
                    visual_scale: None,
                    protocol_blur: self.protocol_blur_for_appearance(appearance),
                    optimized_blur_source: false,
                    special: self.presented_is_special(id),
                })
                .with_animation_role(projections.clone(), SceneAnimationRole::ResizeTarget),
            );
            if let Some(blur) = self.scene_blur_for_view(index, content, appearance, &output_name) {
                elements.push(
                    SceneElement::Blur(blur)
                        .with_animation_role(projections.clone(), SceneAnimationRole::ResizeTarget),
                );
            }
            let color = self.border_color(id, visually_focused).as_f32().into();
            elements.extend(
                self.views[index]
                    .border_elements(outer, content, color, &output_name, radius)
                    .into_iter()
                    .map(|mut border| {
                        border.snapshot_owner = snapshot_owner;
                        border.special = special;
                        border
                    })
                    .map(SceneElement::Border)
                    .map(|element| {
                        element.with_animation_role(
                            projections.clone(),
                            SceneAnimationRole::ResizeTarget,
                        )
                    }),
            );
            if let Some(damage) =
                self.views[index].rounding_damage(radius, outer, &output_name, special)
            {
                elements.push(SceneElement::Damage(damage).with_animation(projections));
            }
        }
        let demands = self.animations.demands(frames);
        elements.extend(demands.into_iter().filter_map(|demand| {
            geometry_rectangle(demand.damage).map(|geometry| {
                SceneElement::Damage(SceneDamage {
                    id: self.animation_damage_id.clone(),
                    commit: CommitCounter::from(frames.generation() as usize),
                    geometry,
                    output_name: demand.output_name,
                    special: false,
                })
            })
        }));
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
                noise: appearance.blur_noise(),
            },
            output_name,
            special,
        ))
    }

    pub(super) fn protocol_blur_for_appearance(
        &self,
        appearance: PresentedAppearance,
    ) -> Option<SceneProtocolBlur> {
        (appearance.blur_enabled() && !appearance.blur_vetoed()).then_some(SceneProtocolBlur {
            mode: appearance.blur_mode(),
            strength: appearance.blur_strength(),
            noise: appearance.blur_noise(),
            alpha: appearance.opacity(),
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
                mode: appearance.popup_blur_mode(),
                strength: appearance.blur_strength(),
                noise: appearance.blur_noise(),
                alpha: popup_blur_alpha(appearance.popup_opacity_value()),
                radius: appearance.popup_corner_radius(),
                visual_epoch: appearance.visual_epoch(),
            })
    }

    pub(super) fn effective_corner_radius(
        &self,
        id: ViewId,
        presented_outer: LayoutRect,
    ) -> sweets_config::CornerRadius {
        let rule = self
            .views
            .iter()
            .find(|view| view.id() == id)
            .and_then(|view| view.opening_decision())
            .and_then(|decision| decision.policy().corner_radius());
        resolved_corner_radius(
            self.window.corner_radius(),
            self.desktop.layout_corner_radius(id),
            rule,
            self.desktop.is_fullscreen(id),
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

    pub(crate) fn surface_under(
        &self,
        point: Point<f64, Logical>,
        output_name: Option<&str>,
    ) -> Option<PointerTarget> {
        if let Some(target) = self.unmanaged_x11_under(point) {
            return Some(target);
        }
        self.managed_surface_under(point, output_name, |_| true)
    }

    pub(crate) fn special_surface_under(
        &self,
        point: Point<f64, Logical>,
        output_name: Option<&str>,
    ) -> Option<PointerTarget> {
        self.managed_surface_under(point, output_name, |id| self.presented_is_special(id))
    }

    fn managed_surface_under(
        &self,
        point: Point<f64, Logical>,
        output_name: Option<&str>,
        include: impl Fn(ViewId) -> bool,
    ) -> Option<PointerTarget> {
        for id in self.presentation_order() {
            if !include(id) {
                continue;
            }
            let Some(view) = self.views.iter().find(|view| view.id() == id) else {
                continue;
            };
            let Some((outer, content)) = self.presented_target(id) else {
                continue;
            };
            let animation_point = crate::animation::GeometryPoint::new(point.x, point.y).ok()?;
            let point = match output_name {
                Some(output_name) => {
                    let active = self.animations.latest_interaction_projection(
                        AnimationTarget::View(id),
                        output_name,
                        animation_point,
                    );
                    let held = self
                        .resize_transactions
                        .animation_hold(id)
                        .and_then(|outputs| {
                            outputs.iter().find_map(|(name, projection)| {
                                (name == output_name).then_some(*projection)
                            })
                        })
                        .map(|projection| projection.inverse_point(animation_point));
                    match active.or(held) {
                        Some(Some(mapped)) => Point::from((mapped.x, mapped.y)),
                        Some(None) => continue,
                        None => point,
                    }
                }
                None if self.animations.has_target(AnimationTarget::View(id))
                    || self.resize_transactions.animation_hold(id).is_some() =>
                {
                    continue;
                }
                None => point,
            };
            let root = view.root_surface().clone();
            let content_location = Point::from(content.location);
            let content_rect = Rectangle::new(content_location, content.size.into());
            let hide_opening_popups = output_name.is_some_and(|output_name| {
                self.animations
                    .opening_hides_popups(AnimationTarget::View(id), output_name)
                    || self
                        .resize_transactions
                        .animation_hold(id)
                        .and_then(|outputs| {
                            outputs.iter().find_map(|(name, projection)| {
                                (name == output_name).then_some(*projection)
                            })
                        })
                        .is_some_and(|projection| {
                            projection.family == AnimationFamily::Open
                                && !projection.done
                                && projection.geometry.size != projection.destination.size
                        })
            });
            let mut surfaces = if hide_opening_popups {
                Vec::new()
            } else {
                PopupManager::popups_for_surface(&root)
                    .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                    .map(|(popup, offset)| {
                        (
                            popup.wl_surface().clone(),
                            content_location + offset - popup.geometry().loc,
                            None,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            surfaces.push((
                root.clone(),
                view.surface_location(content),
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
                    },
                )
            }) {
                return Some(target);
            }
            let outer = Rectangle::new(outer.location.into(), outer.size.into()).to_f64();
            if outer.contains(point) && !content_rect.to_f64().contains(point) {
                return Some(PointerTarget {
                    surface: None,
                    location: point,
                    focus_surface: root,
                });
            }
        }
        None
    }
}

fn resolved_corner_radius(
    global: sweets_config::CornerRadius,
    layout: Option<sweets_config::CornerRadius>,
    rule: Option<sweets_config::CornerRadius>,
    fullscreen: bool,
    smart_gap: bool,
) -> sweets_config::CornerRadius {
    if fullscreen || smart_gap {
        sweets_config::CornerRadius::default()
    } else {
        rule.or(layout).unwrap_or(global)
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use smithay::{
        backend::renderer::{Color32F, element::Id, utils::CommitCounter},
        utils::{Point, Rectangle},
    };

    use super::{
        SceneAnimationRole, SceneBlur, SceneBorder, SceneElement, SceneRounding, SceneSnapshot,
        map_resize_rect, resolved_corner_radius,
    };
    use crate::animation::{
        AnimationInteraction, AnimationProjection, GeometryPoint, GeometryRect, GeometrySize,
        TransitionId,
    };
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
    fn resize_maps_compositor_geometry_without_touching_client_pixels() {
        let destination = Rectangle::new((100, 100).into(), (400, 300).into());
        let current = Rectangle::new((-50, 25).into(), (200, 150).into());
        let inner = Rectangle::new((110, 110).into(), (380, 280).into());

        assert_eq!(
            map_resize_rect(inner, destination, current),
            Some(Rectangle::new((-45, 30).into(), (190, 140).into()))
        );
        assert_eq!(
            map_resize_rect(destination, destination, current),
            Some(current)
        );
        assert_eq!(
            map_resize_rect(
                inner,
                Rectangle::new((0, 0).into(), (0, 300).into()),
                current
            ),
            None
        );
    }

    #[test]
    fn resize_source_keeps_its_owner_cache_across_output_projections() {
        let source = GeometryRect::new(
            GeometryPoint::new(100.0, 50.0).expect("valid point"),
            GeometrySize::new(600.0, 500.0).expect("valid size"),
        );
        let destination = GeometryRect::new(
            GeometryPoint::new(0.0, 0.0).expect("valid point"),
            GeometrySize::new(400.0, 300.0).expect("valid size"),
        );
        let projection = AnimationProjection {
            transition: TransitionId::test(19),
            frame_generation: 4,
            sample: Duration::from_millis(125),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(-100.0, 0.0).expect("valid point"),
                GeometrySize::new(1_000.0, 800.0).expect("valid size"),
            ),
            geometry: GeometryRect::new(
                GeometryPoint::new(50.0, 25.0).expect("valid point"),
                GeometrySize::new(500.0, 400.0).expect("valid size"),
            ),
            source,
            destination,
            content_geometry: GeometryRect::new(
                GeometryPoint::new(56.0, 31.0).expect("valid point"),
                GeometrySize::new(488.0, 388.0).expect("valid size"),
            ),
            source_content: GeometryRect::new(
                GeometryPoint::new(108.0, 58.0).expect("valid point"),
                GeometrySize::new(584.0, 484.0).expect("valid size"),
            ),
            destination_content: GeometryRect::new(
                GeometryPoint::new(4.0, 4.0).expect("valid point"),
                GeometrySize::new(392.0, 292.0).expect("valid size"),
            ),
            clip: None,
            opacity: 1.0,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Resize,
            progress: 0.5,
            done: false,
        };
        let snapshot = SceneElement::Snapshot(SceneSnapshot {
            view_id: crate::desktop::ViewId::test(7),
            output_name: "A".to_owned(),
            source_output_name: "A".to_owned(),
            source_output_origin: Point::from((0, 0)),
            transition: None,
            source_transition: None,
            failure_group: None,
            translation: Point::from((0, 0)),
            clip: None,
            include_border: false,
            border_color: Color32F::BLACK,
            opacity: 1.0,
            special: false,
        })
        .with_animation_role(
            vec![("B".to_owned(), projection)],
            SceneAnimationRole::ResizeSource,
        )
        .projected_for_output("B")
        .expect("source remains at midpoint");
        let SceneElement::Snapshot(snapshot) = snapshot else {
            panic!("resize source remains a snapshot");
        };
        assert_eq!(snapshot.transition, Some(TransitionId::test(19)));
        assert_eq!(snapshot.output_name, "B");
        assert_eq!(snapshot.source_output_name, "A");
        assert_eq!(snapshot.source_output_origin, Point::from((0, 0)));
        assert_eq!(snapshot.translation, Point::from((-100, -75)));
        assert!(!snapshot.include_border);
        assert_eq!(
            snapshot.clip,
            Some(Rectangle::new((56, 31).into(), (488, 388).into()))
        );
    }

    #[test]
    fn display_and_capture_projection_share_geometry_alpha_and_output_clip() {
        let base = SceneElement::Border(SceneBorder {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: Color32F::BLACK,
            geometry: Rectangle::new((200, 20).into(), (100, 80).into()),
            shape: Rectangle::new((200, 20).into(), (100, 80).into()),
            content_radius: CornerRadius::uniform(12),
            width: 4,
            primary: true,
            output_name: "B".to_owned(),
            snapshot_owner: None,
            special: false,
            opacity: 1.0,
        });
        let geometry = GeometryRect::new(
            GeometryPoint::new(100.0, 20.0).expect("valid point"),
            GeometrySize::new(100.0, 80.0).expect("valid size"),
        );
        let destination = GeometryRect::new(
            GeometryPoint::new(200.0, 20.0).expect("valid point"),
            GeometrySize::new(100.0, 80.0).expect("valid size"),
        );
        let projection = AnimationProjection {
            transition: TransitionId::test(1),
            frame_generation: 9,
            sample: Duration::from_millis(125),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("valid point"),
                GeometrySize::new(400.0, 200.0).expect("valid size"),
            ),
            geometry,
            source: geometry,
            destination,
            content_geometry: geometry,
            source_content: geometry,
            destination_content: destination,
            clip: None,
            opacity: 0.5,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Move,
            progress: 0.5,
            done: false,
        };
        let animated = base.with_animation(vec![("A".to_owned(), projection)]);
        let display = animated
            .projected_for_output("A")
            .expect("display projection exists");
        let capture = animated
            .projected_for_output("A")
            .expect("capture projection exists");
        let (SceneElement::Border(display), SceneElement::Border(capture)) = (display, capture)
        else {
            panic!("projected fixture must remain a border");
        };
        assert_eq!(
            display.geometry,
            Rectangle::new((100, 20).into(), (100, 80).into())
        );
        assert_eq!(display.geometry, capture.geometry);
        assert_eq!(display.opacity, 0.5);
        assert_eq!(display.opacity, capture.opacity);
        assert_eq!(display.output_name, "A");
        assert!(animated.projected_for_output("B").is_none());
    }

    #[test]
    fn settled_destination_output_keeps_stable_target_while_source_output_finishes() {
        let destination = Rectangle::new((200, 20).into(), (100, 80).into());
        let base = SceneElement::Border(SceneBorder {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: Color32F::BLACK,
            geometry: destination,
            shape: destination,
            content_radius: CornerRadius::uniform(12),
            width: 4,
            primary: true,
            output_name: "B".to_owned(),
            snapshot_owner: None,
            special: false,
            opacity: 1.0,
        });
        let source = GeometryRect::new(
            GeometryPoint::new(100.0, 20.0).expect("valid point"),
            GeometrySize::new(100.0, 80.0).expect("valid size"),
        );
        let destination_geometry = GeometryRect::new(
            GeometryPoint::new(200.0, 20.0).expect("valid point"),
            GeometrySize::new(100.0, 80.0).expect("valid size"),
        );
        let source_projection = AnimationProjection {
            transition: TransitionId::test(2),
            frame_generation: 10,
            sample: Duration::from_millis(200),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("valid point"),
                GeometrySize::new(200.0, 200.0).expect("valid size"),
            ),
            geometry: source,
            source,
            destination: destination_geometry,
            content_geometry: source,
            source_content: source,
            destination_content: destination_geometry,
            clip: None,
            opacity: 1.0,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Move,
            progress: 0.8,
            done: false,
        };
        // Output B has already submitted its endpoint and is therefore absent
        // from the remaining projection set. Output A still needs its cleanup
        // submission, so the shared transition owner remains alive.
        let animated = base.clone().with_animation_role(
            vec![("A".to_owned(), source_projection)],
            SceneAnimationRole::ResizeTarget,
        );

        let projected = animated
            .projected_for_output("B")
            .expect("settled destination keeps the stable target");
        let SceneElement::Border(projected) = projected else {
            panic!("stable target remains a border");
        };
        assert_eq!(projected.geometry, destination);
        assert_eq!(projected.output_name, "B");
        assert!(
            animated.visible_on_output("B", Rectangle::new((200, 0).into(), (200, 200).into()))
        );

        let visual_source = base.with_animation_role(
            vec![("A".to_owned(), source_projection)],
            SceneAnimationRole::ResizeSource,
        );
        assert!(visual_source.projected_for_output("B").is_none());
    }

    #[test]
    fn complete_scene_retains_owner_missing_from_one_output_projection() {
        let owner = crate::desktop::ViewId::test(12);
        let base = SceneElement::Border(SceneBorder {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: Color32F::BLACK,
            geometry: Rectangle::new((100, 50).into(), (400, 300).into()),
            shape: Rectangle::new((100, 50).into(), (400, 300).into()),
            content_radius: CornerRadius::uniform(12),
            width: 4,
            primary: true,
            output_name: "DP-1".to_owned(),
            snapshot_owner: Some(owner),
            special: false,
            opacity: 1.0,
        });
        let geometry = GeometryRect::new(
            GeometryPoint::new(100.0, 50.0).expect("point"),
            GeometrySize::new(400.0, 300.0).expect("size"),
        );
        let projection = AnimationProjection {
            transition: TransitionId::test(23),
            frame_generation: 7,
            sample: Duration::from_millis(80),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("point"),
                GeometrySize::new(2_560.0, 1_440.0).expect("size"),
            ),
            geometry,
            source: geometry,
            destination: geometry,
            content_geometry: geometry,
            source_content: geometry,
            destination_content: geometry,
            clip: None,
            opacity: 1.0,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Resize,
            progress: 0.5,
            done: false,
        };
        let animated = base.with_animation(vec![("DP-1".to_owned(), projection)]);

        assert!(animated.projected_for_output("DP-2").is_none());
        assert_eq!(animated.snapshot_owner(), Some(owner));
    }

    #[test]
    fn opening_zoom_projects_border_geometry_radius_width_and_alpha_as_one_owner() {
        let base = SceneElement::Border(SceneBorder {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: Color32F::BLACK,
            geometry: Rectangle::new((100, 50).into(), (400, 300).into()),
            shape: Rectangle::new((100, 50).into(), (400, 300).into()),
            content_radius: CornerRadius::uniform(16),
            width: 8,
            primary: true,
            output_name: "A".to_owned(),
            snapshot_owner: None,
            special: false,
            opacity: 0.8,
        });
        let destination = GeometryRect::new(
            GeometryPoint::new(100.0, 50.0).expect("point"),
            GeometrySize::new(400.0, 300.0).expect("size"),
        );
        let current = GeometryRect::new(
            GeometryPoint::new(140.0, 80.0).expect("point"),
            GeometrySize::new(320.0, 240.0).expect("size"),
        );
        let projection = AnimationProjection {
            transition: TransitionId::test(3),
            frame_generation: 1,
            sample: Duration::from_millis(20),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("point"),
                GeometrySize::new(800.0, 600.0).expect("size"),
            ),
            geometry: current,
            source: current,
            destination,
            content_geometry: current,
            source_content: current,
            destination_content: destination,
            clip: None,
            opacity: 0.5,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Open,
            progress: 0.25,
            done: false,
        };
        let projected = base
            .with_animation_role(
                vec![("A".to_owned(), projection)],
                SceneAnimationRole::ResizeTarget,
            )
            .projected_for_output("A")
            .expect("opening border projection");
        let SceneElement::Border(projected) = projected else {
            panic!("projected fixture must remain a border");
        };
        assert_eq!(
            projected.geometry,
            Rectangle::new((140, 80).into(), (320, 240).into())
        );
        assert_eq!(projected.width, 6);
        assert_eq!(projected.content_radius, CornerRadius::uniform(13));
        assert_eq!(projected.opacity, 0.4);
    }

    #[test]
    fn failed_close_snapshot_omits_the_visual_instead_of_exposing_its_backdrop() {
        let view = crate::desktop::ViewId::test(17);
        let geometry = GeometryRect::new(
            GeometryPoint::new(100.0, 50.0).expect("point"),
            GeometrySize::new(400.0, 300.0).expect("size"),
        );
        let transition = TransitionId::test(29);
        let projection = AnimationProjection {
            transition,
            frame_generation: 4,
            sample: Duration::from_millis(80),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("point"),
                GeometrySize::new(800.0, 600.0).expect("size"),
            ),
            geometry,
            source: geometry,
            destination: geometry,
            content_geometry: geometry,
            source_content: geometry,
            destination_content: geometry,
            clip: None,
            opacity: 0.6,
            interaction: AnimationInteraction::VisualOnly,
            family: crate::animation::AnimationFamily::Close,
            progress: 0.4,
            done: false,
        };
        let snapshot = SceneElement::Snapshot(SceneSnapshot {
            view_id: view,
            output_name: "A".to_owned(),
            source_output_name: "A".to_owned(),
            source_output_origin: Point::from((0, 0)),
            transition: None,
            source_transition: None,
            failure_group: None,
            translation: Point::from((0, 0)),
            clip: None,
            include_border: true,
            border_color: Color32F::BLACK,
            opacity: 0.8,
            special: false,
        })
        .with_animation(vec![("A".to_owned(), projection)]);

        let projected = snapshot
            .projected_for_output("A")
            .expect("available close snapshot");
        let SceneElement::Snapshot(projected) = projected else {
            panic!("close fixture must remain a snapshot");
        };
        assert_eq!(projected.transition, Some(transition));
        assert_eq!(projected.failure_group, Some(transition));
        assert!(projected.include_border);
        assert!((projected.opacity - 0.48).abs() < f32::EPSILON);
        assert!(
            snapshot
                .projected_for_output_with_failed_snapshots("A", &[transition])
                .is_none()
        );

        let predecessor = TransitionId::test(18);
        let inherited_source = SceneElement::Snapshot(SceneSnapshot {
            view_id: view,
            output_name: "A".to_owned(),
            source_output_name: "A".to_owned(),
            source_output_origin: Point::from((0, 0)),
            transition: Some(predecessor),
            source_transition: None,
            failure_group: None,
            translation: Point::from((0, 0)),
            clip: Some(Rectangle::new((120, 70).into(), (160, 260).into())),
            include_border: false,
            border_color: Color32F::BLACK,
            opacity: 0.8,
            special: false,
        })
        .with_animation(vec![("A".to_owned(), projection)])
        .projected_for_output("A")
        .expect("resize source remains independently frozen during close");
        let SceneElement::Snapshot(inherited_source) = inherited_source else {
            panic!("close source fixture must remain a snapshot");
        };
        assert_eq!(inherited_source.transition, Some(predecessor));
        assert_eq!(inherited_source.failure_group, Some(transition));
        assert!(!inherited_source.include_border);
        assert_eq!(
            inherited_source.clip,
            Some(Rectangle::new((120, 70).into(), (160, 260).into()))
        );
    }

    #[test]
    fn move_projection_translates_every_scene_blur_coordinate_together() {
        let base = SceneElement::Blur(SceneBlur {
            id: Id::new(),
            commit: CommitCounter::default(),
            geometry: Rectangle::new((200, 20).into(), (100, 80).into()),
            radius: CornerRadius::uniform(12),
            regions: Some(Arc::new(vec![
                Rectangle::new((205, 25).into(), (20, 10).into()),
                Rectangle::new((230, 40).into(), (30, 20).into()),
            ])),
            clip: Some(SceneRounding {
                geometry: Rectangle::new((200, 20).into(), (100, 80).into()),
                radius: CornerRadius::uniform(12),
            }),
            mode: sweets_config::BlurMode::Scene,
            strength: sweets_config::BlurStrength::DEFAULT,
            noise: sweets_config::BlurNoise::DEFAULT,
            alpha: 0.8,
            alpha_mask: None,
            output_name: "B".to_owned(),
            special: false,
        });
        let projection = AnimationProjection {
            transition: TransitionId::test(2),
            frame_generation: 10,
            sample: Duration::from_millis(125),
            output_bounds: GeometryRect::new(
                GeometryPoint::new(0.0, 0.0).expect("valid point"),
                GeometrySize::new(400.0, 200.0).expect("valid size"),
            ),
            geometry: GeometryRect::new(
                GeometryPoint::new(100.0, 50.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            source: GeometryRect::new(
                GeometryPoint::new(100.0, 50.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            destination: GeometryRect::new(
                GeometryPoint::new(200.0, 20.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            content_geometry: GeometryRect::new(
                GeometryPoint::new(100.0, 50.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            source_content: GeometryRect::new(
                GeometryPoint::new(100.0, 50.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            destination_content: GeometryRect::new(
                GeometryPoint::new(200.0, 20.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            clip: None,
            opacity: 0.5,
            interaction: AnimationInteraction::Interactive,
            family: crate::animation::AnimationFamily::Move,
            progress: 0.5,
            done: false,
        };
        let projected = base
            .with_animation(vec![("A".to_owned(), projection)])
            .projected_for_output("A")
            .expect("blur projection exists");
        let SceneElement::Blur(projected) = projected else {
            panic!("projected fixture must remain a blur");
        };
        assert_eq!(
            projected.geometry,
            Rectangle::new((100, 50).into(), (100, 80).into())
        );
        assert_eq!(
            projected.clip.expect("rounded clip").geometry,
            Rectangle::new((100, 50).into(), (100, 80).into())
        );
        assert_eq!(
            projected.regions.expect("exact regions").as_ref(),
            &[
                Rectangle::new((105, 55).into(), (20, 10).into()),
                Rectangle::new((130, 70).into(), (30, 20).into()),
            ]
        );
        assert_eq!(projected.alpha, 0.4);
        assert_eq!(projected.output_name, "A");
    }
}
