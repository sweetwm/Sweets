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
use crate::animation::{AnimationFrameSet, AnimationProjection, AnimationTarget};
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
    pub(crate) protocol_blur: Option<SceneProtocolBlur>,
    pub(crate) optimized_blur_source: bool,
    pub(crate) special: bool,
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
}

impl SceneAnimation {
    pub(crate) fn projection(&self, output_name: &str) -> Option<AnimationProjection> {
        self.projections
            .iter()
            .find_map(|(name, projection)| (name == output_name).then_some(*projection))
    }
}

impl SceneElement {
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
                .projection(output_name)
                .and_then(|projection| animated.base.projected(projection, output_name))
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
            Self::Snapshot(snapshot) => snapshot.output_name == output_name,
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
            })
        }
    }

    pub(crate) fn projected_for_output(&self, output_name: &str) -> Option<Self> {
        match self {
            Self::Animated(animated) => animated
                .projection(output_name)
                .and_then(|projection| animated.base.projected(projection, output_name)),
            _ => Some(self.clone()),
        }
    }

    fn projected(&self, projection: AnimationProjection, output_name: &str) -> Option<Self> {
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
            }
            Self::Damage(damage) => {
                damage.geometry.loc += offset;
                damage.output_name = output_name.to_owned();
            }
            Self::Animated(_) => return None,
        }
        Some(projected)
    }
}

fn checked_round(value: f64) -> Option<i32> {
    let rounded = value.round();
    (rounded >= f64::from(i32::MIN) && rounded <= f64::from(i32::MAX)).then_some(rounded as i32)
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
        let ids = self.presentation_order().collect::<Vec<_>>();
        let visually_focused = self.visually_focused_view();
        let mut elements = self
            .unmanaged_x11_scene_surfaces()
            .into_iter()
            .map(SceneElement::Surface)
            .collect::<Vec<_>>();
        elements.extend(self.closing_presentations.iter().flat_map(|closing| {
            let mut elements = vec![SceneElement::Snapshot(SceneSnapshot {
                view_id: closing.view_id,
                output_name: closing.output_name.clone(),
                border_color: super::border::resolved_border_color(
                    self.border,
                    visually_focused == Some(closing.view_id),
                    closing.urgent,
                )
                .as_f32()
                .into(),
                opacity: closing.opacity,
                special: self.presented_is_special(closing.view_id),
            })];
            elements.extend(closing.effects.iter().cloned().map(SceneElement::Blur));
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
            let snapshot_owner = ((!self.desktop.is_floating(id) || self.desktop.is_covering(id))
                && self.desktop.output_contains(&output_name, outer))
            .then_some(id);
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
                        protocol_blur,
                        optimized_blur_source: false,
                        special,
                    })
                    .with_animation(projections.clone()),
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
                        elements.push(SceneElement::Blur(blur).with_animation(projections.clone()));
                    }
                }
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
                    protocol_blur: self.protocol_blur_for_appearance(appearance),
                    optimized_blur_source: false,
                    special: self.presented_is_special(id),
                })
                .with_animation(projections.clone()),
            );
            if let Some(blur) = self.scene_blur_for_view(index, content, appearance, &output_name) {
                elements.push(SceneElement::Blur(blur).with_animation(projections.clone()));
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
                    .map(|element| element.with_animation(projections.clone())),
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
            let mut surfaces = PopupManager::popups_for_surface(&root)
                .filter(|(popup, _)| self.popup_is_mapped(popup.wl_surface()))
                .map(|(popup, offset)| {
                    (
                        popup.wl_surface().clone(),
                        content_location + offset - popup.geometry().loc,
                        None,
                    )
                })
                .collect::<Vec<_>>();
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
        utils::Rectangle,
    };

    use super::{SceneBlur, SceneBorder, SceneElement, SceneRounding, resolved_corner_radius};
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
            geometry,
            destination,
            clip: None,
            opacity: 0.5,
            interaction: AnimationInteraction::Interactive,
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
            geometry: GeometryRect::new(
                GeometryPoint::new(100.0, 50.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            destination: GeometryRect::new(
                GeometryPoint::new(200.0, 20.0).expect("valid point"),
                GeometrySize::new(100.0, 80.0).expect("valid size"),
            ),
            clip: None,
            opacity: 0.5,
            interaction: AnimationInteraction::Interactive,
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
