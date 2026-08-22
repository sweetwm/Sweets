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
        TextureRoundingMapping, fitted_radius, shaders, will_clip,
    },
};

pub(super) struct CloseSnapshotCache {
    snapshots: RefCell<HashMap<ViewId, CachedSnapshot>>,
    stats: RefCell<CloseSnapshotStats>,
    profile: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct CloseSnapshotStats {
    pub(super) created: u64,
    pub(super) reused: u64,
    pub(super) released: u64,
    pub(super) live_entries: usize,
    pub(super) max_live_entries: usize,
}

pub(super) struct SnapshotRefresh {
    enabled: bool,
    entries: HashMap<ViewId, CachedSnapshot>,
    retained: HashSet<ViewId>,
}

pub(super) struct SnapshotSurfacePresentation {
    pub(super) clip: Rectangle<i32, Physical>,
    pub(super) rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
}

pub(super) struct SnapshotContentReplacement {
    pub(super) view_id: ViewId,
    pub(super) texture: GlesTexture,
    pub(super) content: Rectangle<i32, Logical>,
    pub(super) output_geometry: Rectangle<i32, Logical>,
    pub(super) output_scale: f64,
    pub(super) opacity: f32,
    pub(super) radius: sweets_config::CornerRadius,
}

#[derive(Default)]
struct CachedSnapshot {
    elements: Vec<CachedRenderElement>,
    resize_source: Option<Vec<CachedRenderElement>>,
    has_content: bool,
    /// True when the content element already contains the border, which is how
    /// a whole-object opening publishes itself. Such a snapshot must not also
    /// take the frame's separate border elements, or it draws them twice.
    borders_included: bool,
}

impl CachedSnapshot {
    /// Replaces the cached borders, keeping the content element first so the
    /// border still draws over it.
    fn replace_borders(&mut self, borders: Vec<CachedRenderElement>) {
        self.elements
            .retain(|element| !matches!(element, CachedRenderElement::Border { .. }));
        self.elements.extend(borders);
    }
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
        color: Color32F,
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
    pub(super) fn new(profile: bool) -> Self {
        Self {
            snapshots: RefCell::new(HashMap::new()),
            stats: RefCell::new(CloseSnapshotStats::default()),
            profile,
        }
    }

    pub(super) fn render(
        &self,
        renderer: &mut GlesRenderer,
        view_id: ViewId,
        fade: f32,
        output_scale: f64,
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    ) -> Option<Vec<SceneRenderElement>> {
        let snapshots = self.snapshots.borrow();
        let snapshot = snapshots
            .get(&view_id)
            .filter(|snapshot| snapshot.has_content)?;
        if self.profile {
            let mut stats = self.stats.borrow_mut();
            stats.reused = stats.reused.saturating_add(1);
        }
        Some(
            snapshot
                .elements
                .iter()
                .filter_map(|element| {
                    element.render(renderer, output_scale, white, fade.clamp(0.0, 1.0))
                })
                .collect(),
        )
    }

    pub(super) fn finish_refresh(&self, refresh: SnapshotRefresh) {
        if !refresh.enabled {
            return;
        }
        let mut snapshots = self.snapshots.borrow_mut();
        let before = self
            .profile
            .then(|| snapshots.keys().copied().collect::<HashSet<_>>());
        for (owner, snapshot) in refresh.entries {
            if snapshot.has_content {
                snapshots.insert(owner, snapshot);
                continue;
            }
            // Borders with no content of their own. The view is drawn from a
            // transition's accepted texture this frame rather than from its
            // live surface, so its content is already in the map and only the
            // border is missing - and discarding the entry is what left a
            // window closed mid-resize with no border at all.
            if let Some(existing) = snapshots.get_mut(&owner)
                && !existing.borders_included
            {
                existing.replace_borders(snapshot.elements);
            }
        }
        snapshots.retain(|owner, _| refresh.retained.contains(owner));
        if let Some(before) = before {
            let created = snapshots
                .keys()
                .filter(|owner| !before.contains(owner))
                .count();
            let released = before
                .iter()
                .filter(|owner| !snapshots.contains_key(owner))
                .count();
            let mut stats = self.stats.borrow_mut();
            stats.created = stats.created.saturating_add(created as u64);
            stats.released = stats.released.saturating_add(released as u64);
            stats.live_entries = snapshots.len();
            stats.max_live_entries = stats.max_live_entries.max(snapshots.len());
        }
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
        select_resize_source(&snapshot.elements, snapshot.resize_source.as_deref())
            .iter()
            .filter_map(|element| element.render_content(output_scale, 1.0))
            .collect()
    }

    /// Replaces the cached content, keeping any cached borders.
    ///
    /// `resize_source` is the opaque copy a resize interrupting this
    /// presentation must sample. The cached content carries the presentation's
    /// own alpha so a close can hold it, and a resize applies its interpolated
    /// opacity itself, so sampling that copy would fade it twice.
    pub(super) fn replace_accepted_content(
        &self,
        renderer: &GlesRenderer,
        replacement: SnapshotContentReplacement,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        self.replace_accepted_texture(renderer, replacement, true, resize_source);
    }

    pub(super) fn replace_accepted_whole_object(
        &self,
        renderer: &GlesRenderer,
        replacement: SnapshotContentReplacement,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        self.replace_accepted_texture(renderer, replacement, false, resize_source);
    }

    fn replace_accepted_texture(
        &self,
        renderer: &GlesRenderer,
        replacement: SnapshotContentReplacement,
        preserve_borders: bool,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        let SnapshotContentReplacement {
            view_id,
            texture,
            content,
            output_geometry,
            output_scale,
            opacity,
            radius,
        } = replacement;
        let clip = super::geometry::physical_rect_from_rounded_edges(
            content,
            output_geometry,
            output_scale,
        );
        let texture_size = texture.size();
        let rounding = (!radius.is_zero()).then(|| {
            let shape = Rectangle::new(
                (content.loc - output_geometry.loc).to_f64(),
                content.size.to_f64(),
            );
            let mapping = TextureRoundingMapping {
                buffer_size: (texture_size.w, texture_size.h).into(),
                view_src: Rectangle::from_size(Size::<f64, Logical>::from((
                    f64::from(texture_size.w),
                    f64::from(texture_size.h),
                ))),
                transform: smithay::utils::Transform::Normal,
                y_inverted: false,
            };
            (shape, fitted_radius(radius, shape.size), mapping)
        });
        let buffer = TextureBuffer::from_texture(
            renderer,
            texture,
            1,
            smithay::utils::Transform::Normal,
            None,
        );
        // Always the whole texture. It is the accepted size for an ordinary
        // content replacement and larger than the destination whenever the
        // presentation scales one whole object into it - a zoom opening, or a
        // resize still carrying an opening's transform. Deriving the source
        // from the destination instead sampled the top-left corner of the
        // window at 1:1 in the second case.
        let mut snapshots = self.snapshots.borrow_mut();
        let existed = self.profile && snapshots.contains_key(&view_id);
        let borders = if preserve_borders {
            snapshots
                .get(&view_id)
                .into_iter()
                .flat_map(|snapshot| snapshot.elements.iter())
                .filter(|element| matches!(element, CachedRenderElement::Border { .. }))
                .cloned()
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        tracing::debug!(
            ?view_id,
            preserve_borders,
            borders = borders.len(),
            existing = snapshots.get(&view_id).map(|s| s.elements.len()),
            "PROBE replace_accepted_texture"
        );
        let mut elements = vec![CachedRenderElement::Texture {
            buffer,
            location: clip.loc.to_f64(),
            alpha: opacity.clamp(0.0, 1.0),
            src: Rectangle::from_size(Size::<f64, Logical>::from((
                f64::from(texture_size.w),
                f64::from(texture_size.h),
            ))),
            size: content.size,
            clip,
            rounding,
        }];
        elements.extend(borders);
        let resize_source = resize_source.map(|replacement| {
            let texture_size = replacement.texture.size();
            let clip = super::geometry::physical_rect_from_rounded_edges(
                replacement.content,
                replacement.output_geometry,
                replacement.output_scale,
            );
            vec![CachedRenderElement::Texture {
                buffer: TextureBuffer::from_texture(
                    renderer,
                    replacement.texture,
                    1,
                    smithay::utils::Transform::Normal,
                    None,
                ),
                location: clip.loc.to_f64(),
                alpha: replacement.opacity.clamp(0.0, 1.0),
                src: Rectangle::from_size(Size::<f64, Logical>::from((
                    f64::from(texture_size.w),
                    f64::from(texture_size.h),
                ))),
                size: replacement.content.size,
                clip,
                rounding: None,
            }]
        });
        snapshots.insert(
            view_id,
            CachedSnapshot {
                elements,
                resize_source,
                has_content: true,
                borders_included: !preserve_borders,
            },
        );
        if self.profile {
            let mut stats = self.stats.borrow_mut();
            if existed {
                stats.reused = stats.reused.saturating_add(1);
            } else {
                stats.created = stats.created.saturating_add(1);
            }
            stats.live_entries = snapshots.len();
            stats.max_live_entries = stats.max_live_entries.max(snapshots.len());
        }
    }

    pub(super) fn stats(&self) -> CloseSnapshotStats {
        if self.profile {
            *self.stats.borrow()
        } else {
            CloseSnapshotStats::default()
        }
    }
}

fn select_resize_source<'a, T>(close_presentation: &'a [T], dedicated: Option<&'a [T]>) -> &'a [T] {
    dedicated.unwrap_or(close_presentation)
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
                color: border.color,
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
        let cached = elements
            .filter_map(|element| {
                CachedRenderElement::from_surface(
                    renderer,
                    element,
                    output_scale,
                    presentation.clip,
                    presentation.rounding,
                )
            })
            .collect::<Vec<_>>();
        let entry = self.entries.entry(owner).or_default();
        entry.has_content |= !cached.is_empty();
        entry.elements.extend(cached);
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
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
        fade: f32,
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
                    Some(*alpha * fade),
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
                color,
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
                        *color * fade,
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
                        *color * fade,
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
                        *color * fade,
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
                        *color * *alpha * fade,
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
                        *color * *alpha * fade,
                        Kind::Unspecified,
                    )
                    .into(),
                )
            }
        }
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
    use super::select_resize_source;

    #[test]
    fn zoom_close_and_resize_keep_distinct_accepted_representations() {
        let whole_object = ["content-plus-border"];
        let raw_content = ["content-only"];
        assert_eq!(
            select_resize_source(&whole_object, Some(&raw_content)),
            &raw_content
        );
        assert_eq!(select_resize_source(&whole_object, None), &whole_object);
    }
}
