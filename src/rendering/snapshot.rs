use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use smithay::{
    backend::renderer::{
        Color32F, Texture,
        element::{
            Element, Id, Kind,
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, WaylandSurfaceTexture},
            texture::{TextureBuffer, TextureRenderElement},
            utils::CropRenderElement,
        },
        gles::{GlesRenderer, GlesTexture},
        utils::CommitCounter,
    },
    utils::{Logical, Physical, Point, Rectangle, Size},
};

use crate::{desktop::ViewId, shell::SceneBorder};

use super::{
    SceneRenderElement,
    rounding::{
        RoundedBorderRenderElement, RoundedColorRenderElement, RoundedTextureRenderElement,
        TextureRoundingMapping, shaders, will_clip,
    },
};

pub(super) struct CloseSnapshotCache {
    snapshots: RefCell<HashMap<ViewId, CachedSnapshot>>,
}

pub(super) struct SnapshotRefresh {
    enabled: bool,
    entries: HashMap<ViewId, CachedSnapshot>,
    retained: HashSet<ViewId>,
}

pub(super) struct SnapshotSurfacePresentation {
    pub(super) clip: Rectangle<i32, Physical>,
    pub(super) rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    pub(super) opacity: f32,
}

#[derive(Default)]
struct CachedSnapshot {
    elements: Vec<CachedRenderElement>,
    opacity: Option<f32>,
}

#[derive(Clone)]
enum CachedRenderElement {
    Texture {
        buffer: TextureBuffer<GlesTexture>,
        location: Point<f64, Physical>,
        alpha: f32,
        src: Rectangle<f64, Logical>,
        size: Size<i32, Logical>,
        clip: Rectangle<i32, Physical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4], TextureRoundingMapping)>,
    },
    Border {
        id: Id,
        commit: CommitCounter,
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
    Solid {
        id: Id,
        commit: CommitCounter,
        color: Color32F,
        alpha: f32,
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
}

impl CloseSnapshotCache {
    pub(super) fn new() -> Self {
        Self {
            snapshots: RefCell::new(HashMap::new()),
        }
    }

    pub(super) fn render(
        &self,
        renderer: &mut GlesRenderer,
        view_id: ViewId,
        opacity: f32,
        output_scale: f64,
        border_color: Color32F,
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    ) -> Vec<SceneRenderElement> {
        let snapshots = self.snapshots.borrow();
        let Some(snapshot) = snapshots.get(&view_id) else {
            return Vec::new();
        };
        let captured = snapshot.opacity.unwrap_or(opacity);
        let alpha_scale = compositor_alpha_scale(captured, opacity);
        snapshot
            .elements
            .iter()
            .filter_map(|element| {
                element.render(renderer, output_scale, border_color, white, alpha_scale)
            })
            .collect()
    }

    pub(super) fn finish_refresh(&self, refresh: SnapshotRefresh) {
        if !refresh.enabled {
            return;
        }
        let mut snapshots = self.snapshots.borrow_mut();
        for (owner, snapshot) in refresh.entries {
            if !snapshot.elements.is_empty() && snapshot.opacity.is_some() {
                snapshots.insert(owner, snapshot);
            }
        }
        snapshots.retain(|owner, _| refresh.retained.contains(owner));
    }

    pub(super) fn content_elements(
        &self,
        view_id: ViewId,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        let snapshots = self.snapshots.borrow();
        let Some(snapshot) = snapshots.get(&view_id) else {
            return Vec::new();
        };
        let alpha_scale = snapshot
            .opacity
            .map_or(1.0, |captured| compositor_alpha_scale(captured, 1.0));
        snapshot
            .elements
            .iter()
            .filter_map(|element| element.render_content(output_scale, alpha_scale))
            .collect()
    }

    pub(super) fn replace_resize_content(
        &self,
        renderer: &GlesRenderer,
        view_id: ViewId,
        texture: GlesTexture,
        content: Rectangle<i32, Logical>,
        output_geometry: Rectangle<i32, Logical>,
        output_scale: f64,
    ) {
        let clip = super::geometry::physical_rect_from_rounded_edges(
            content,
            output_geometry,
            output_scale,
        );
        let buffer = TextureBuffer::from_texture(
            renderer,
            texture,
            1,
            smithay::utils::Transform::Normal,
            None,
        );
        let mut snapshots = self.snapshots.borrow_mut();
        let borders = snapshots
            .get(&view_id)
            .into_iter()
            .flat_map(|snapshot| snapshot.elements.iter())
            .filter(|element| matches!(element, CachedRenderElement::Border { .. }))
            .cloned()
            .collect::<Vec<_>>();
        let mut elements = vec![CachedRenderElement::Texture {
            buffer,
            location: clip.loc.to_f64(),
            alpha: 1.0,
            src: Rectangle::from_size(Size::<f64, Logical>::from((
                f64::from(clip.size.w),
                f64::from(clip.size.h),
            ))),
            size: content.size,
            clip,
            rounding: None,
        }];
        elements.extend(borders);
        snapshots.insert(
            view_id,
            CachedSnapshot {
                opacity: Some(1.0),
                elements,
            },
        );
    }
}

impl SnapshotRefresh {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            entries: HashMap::new(),
            retained: HashSet::new(),
        }
    }

    pub(super) fn retain(&mut self, owner: ViewId) {
        if self.enabled {
            self.retained.insert(owner);
        }
    }

    pub(super) fn cache_external_opacity(&mut self, owner: ViewId, opacity: f32) {
        if !self.enabled {
            return;
        }
        self.retained.insert(owner);
        self.entries.entry(owner).or_default().opacity = Some(opacity);
    }

    pub(super) fn cache_border(
        &mut self,
        owner: Option<ViewId>,
        border: SceneBorder,
        geometry: Rectangle<i32, Physical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        let logical_size = if ring.is_some() {
            border.shape.size
        } else {
            border.geometry.size
        };
        self.retained.insert(owner);
        self.entries
            .entry(owner)
            .or_default()
            .elements
            .push(CachedRenderElement::Border {
                id: border.id,
                commit: border.commit,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            });
    }

    pub(super) fn cache_surface<'a>(
        &mut self,
        owner: Option<ViewId>,
        renderer: &GlesRenderer,
        elements: impl Iterator<Item = &'a WaylandSurfaceRenderElement<GlesRenderer>>,
        output_scale: f64,
        presentation: SnapshotSurfacePresentation,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        self.retained.insert(owner);
        let entry = self.entries.entry(owner).or_default();
        entry.opacity = Some(presentation.opacity);
        entry.elements.extend(elements.filter_map(|element| {
            CachedRenderElement::from_surface(
                renderer,
                element,
                output_scale,
                presentation.clip,
                presentation.rounding,
            )
        }));
    }
}

impl CachedRenderElement {
    fn render_content(
        &self,
        output_scale: f64,
        compositor_alpha_scale: f32,
    ) -> Option<SceneRenderElement> {
        match self {
            Self::Texture {
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                ..
            } => CropRenderElement::from_element(
                TextureRenderElement::from_texture_buffer(
                    *location,
                    buffer,
                    Some(*alpha * compositor_alpha_scale),
                    Some(*src),
                    Some(*size),
                    Kind::Unspecified,
                ),
                output_scale,
                *clip,
            )
            .map(Into::into),
            Self::Solid {
                id,
                commit,
                color,
                alpha,
                geometry,
                ..
            } => Some(
                SolidColorRenderElement::new(
                    id.clone(),
                    *geometry,
                    *commit,
                    *color * *alpha * compositor_alpha_scale,
                    Kind::Unspecified,
                )
                .into(),
            ),
            Self::Border { .. } => None,
        }
    }

    fn from_surface(
        renderer: &GlesRenderer,
        element: &WaylandSurfaceRenderElement<GlesRenderer>,
        output_scale: f64,
        clip: Rectangle<i32, Physical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    ) -> Option<Self> {
        let geometry = element.geometry(output_scale.into());
        match element.texture() {
            WaylandSurfaceTexture::Texture(texture) => Some(Self::Texture {
                buffer: TextureBuffer::from_texture(
                    renderer,
                    texture.clone(),
                    buffer_scale(element, texture),
                    element.transform(),
                    None,
                ),
                location: geometry.loc.to_f64(),
                alpha: element.alpha(),
                src: element.view().src,
                size: element.view().dst,
                clip,
                rounding: rounding.map(|(shape, radius)| {
                    (shape, radius, TextureRoundingMapping::from_surface(element))
                }),
            }),
            WaylandSurfaceTexture::SolidColor(color) => Some(Self::Solid {
                id: element.id().clone(),
                commit: element.current_commit(),
                color: *color,
                alpha: element.alpha(),
                geometry,
                logical_size: element.view().dst,
                rounding,
            }),
        }
    }

    fn render(
        &self,
        renderer: &mut GlesRenderer,
        output_scale: f64,
        border_color: Color32F,
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
        compositor_alpha_scale: f32,
    ) -> Option<SceneRenderElement> {
        match self {
            Self::Texture {
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                rounding,
            } => {
                let element = TextureRenderElement::from_texture_buffer(
                    *location,
                    buffer,
                    Some(*alpha * compositor_alpha_scale),
                    Some(*src),
                    Some(*size),
                    Kind::Unspecified,
                );
                if let Some((shape, radius, mapping)) = rounding
                    && will_clip(&element, output_scale, *shape, *radius)
                    && let (Some(shader), _, _) = shaders(renderer)
                {
                    return Some(
                        RoundedTextureRenderElement::from_snapshot(
                            element,
                            output_scale,
                            *shape,
                            *radius,
                            *mapping,
                            shader,
                        )
                        .into(),
                    );
                }
                CropRenderElement::from_element(element, output_scale, *clip).map(Into::into)
            }
            Self::Border {
                id,
                commit,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            } => {
                if let Some((inner_shape, inner_radius)) = ring
                    && radius.iter().any(|radius| *radius > 0.0)
                    && let (_, _, Some(shader)) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedBorderRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        border_color,
                        *geometry,
                        *shape,
                        *inner_shape,
                        *radius,
                        *inner_radius,
                        output_scale,
                        shader,
                    ).into());
                }
                if ring.is_some() {
                    return None;
                }
                if radius.iter().any(|radius| *radius > 0.0)
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedColorRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        border_color,
                        *shape,
                        *radius,
                        output_scale,
                        shader,
                    ).into());
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        *geometry,
                        *commit,
                        border_color,
                        Kind::Unspecified,
                    )
                    .into(),
                )
            }
            Self::Solid {
                id,
                commit,
                color,
                alpha,
                geometry,
                logical_size,
                rounding,
            } => {
                if let Some((shape, radius)) = rounding
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) = smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        geometry.loc.to_f64(),
                        white,
                        None,
                        Some(Rectangle::from_size((1.0, 1.0).into())),
                        Some(*logical_size),
                        Kind::Unspecified,
                    )
                {
                    return Some(RoundedColorRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        *color * *alpha * compositor_alpha_scale,
                        *shape,
                        *radius,
                        output_scale,
                        shader,
                    ).into());
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        *geometry,
                        *commit,
                        *color * *alpha * compositor_alpha_scale,
                        Kind::Unspecified,
                    )
                    .into(),
                )
            }
        }
    }
}

fn compositor_alpha_scale(captured: f32, presented: f32) -> f32 {
    if captured > 0.0 {
        presented / captured
    } else {
        1.0
    }
}

fn buffer_scale(element: &WaylandSurfaceRenderElement<GlesRenderer>, texture: &GlesTexture) -> i32 {
    let logical = element.buffer_size();
    let buffer = texture.size();
    let scale = if element.transform().degrees() % 180 == 90 {
        buffer.h.checked_div(logical.w)
    } else {
        buffer.w.checked_div(logical.w)
    };
    scale.unwrap_or(1).max(1)
}

#[cfg(test)]
mod tests {
    use super::compositor_alpha_scale;

    #[test]
    fn close_snapshot_replaces_captured_policy_alpha_once() {
        assert_eq!(compositor_alpha_scale(0.5, 0.5), 1.0);
        assert_eq!(0.4 * compositor_alpha_scale(0.5, 0.25), 0.2);
        assert_eq!(0.4 * compositor_alpha_scale(0.5, 1.0), 0.8);
        assert_eq!(compositor_alpha_scale(0.0, 0.0), 1.0);
    }
}
