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
        utils::{Buffer as RendererBuffer, CommitCounter},
    },
    utils::{Logical, Physical, Point, Rectangle, Scale, Size},
};

use crate::{
    desktop::ViewId,
    shell::{BorderFill, ImageId, SceneBorder, SceneFillKind},
};

mod blur;
mod frozen;
mod retained;
mod space;

use blur::CachedBlur;
pub(super) use frozen::{FrozenLayerImage, pixel_texture};

pub(super) use space::SnapshotOutputSpace;

use super::{
    SceneRenderElement,
    blur::RetainedAlphaMask,
    rounding::{
        RoundedBorderRenderElement, RoundedColorRenderElement, RoundedTextureRenderElement,
        TextureRoundingMapping, fitted_radius, shaders, shadow_shader, will_clip,
    },
    shadow::ShadowRenderElement,
};

/// one renderer's image of each managed view, as the last frame drew it
pub(crate) struct ViewImageCache {
    snapshots: RefCell<HashMap<ImageId, CachedSnapshot>>,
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
    entries: HashMap<ImageId, CachedSnapshot>,
    retained: HashSet<ImageId>,
}

pub(super) struct SnapshotSurfacePresentation {
    pub(super) clip: Rectangle<i32, Physical>,
    /// where this frame's window content rectangle sits, before the output
    /// boundary is applied to it
    pub(super) content: Option<Rectangle<i32, Physical>>,
    pub(super) rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
}

/// one renderer image of one view, ready to be cropped into a transition
/// source.
#[derive(Default)]
pub(super) struct CachedContentImage {
    /// keeps imported pixels valid until the consumer's copy fence completes
    pub(super) buffers: Vec<RendererBuffer>,
    pub(super) elements: Vec<SceneRenderElement>,
    pub(super) content: Option<Rectangle<i32, Physical>>,
}

pub(super) struct SnapshotContentReplacement {
    pub(super) view_id: ViewId,
    pub(super) texture: GlesTexture,
    pub(super) content: Rectangle<i32, Logical>,
    pub(super) space: SnapshotOutputSpace,
    pub(super) opacity: f32,
    pub(super) radius: sweets_config::CornerRadius,
}

#[derive(Default)]
struct CachedSnapshot {
    elements: Vec<CachedRenderElement>,
    layer_alpha_mask: Option<RetainedAlphaMask>,
    content: Option<Rectangle<i32, Physical>>,
    resize_source: Option<Vec<CachedRenderElement>>,
    resize_source_content: Option<Rectangle<i32, Physical>>,
    space: Option<SnapshotOutputSpace>,
    has_content: bool,
    borders_included: bool,
    separate_surfaces: bool,
}

impl CachedSnapshot {
    /// the space this image has to be converted from to reach `target`, or
    /// `None` when it is already expressed there
    fn relocation_from<'a>(
        &'a self,
        target: &SnapshotOutputSpace,
    ) -> Option<&'a SnapshotOutputSpace> {
        self.space.as_ref().filter(|held| *held != target)
    }

    /// the list a resize samples, with the rectangle it is anchored at
    fn resize_source_image(&self) -> (&[CachedRenderElement], Option<Rectangle<i32, Physical>>) {
        self.resize_source
            .as_deref()
            .map_or((self.elements.as_slice(), self.content), |dedicated| {
                (dedicated, self.resize_source_content)
            })
    }

    /// replaces the cached shaped fills, keeping each on the side of the
    /// content it belongs on
    fn replace_fills(&mut self, fills: Vec<CachedRenderElement>) {
        self.elements
            .retain(|element| !matches!(element, CachedRenderElement::Border { .. }));
        let (over, beside): (Vec<_>, Vec<_>) = fills.into_iter().partition(|element| {
            matches!(element, CachedRenderElement::Border { kind, .. } if kind.covers_content())
        });
        let mut ordered = over;
        ordered.append(&mut self.elements);
        ordered.extend(beside);
        self.elements = ordered;
    }
}

#[derive(Clone)]
enum CachedRenderElement {
    Blur(Box<CachedBlur>),
    Texture {
        client_buffer: Option<RendererBuffer>,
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
        kind: SceneFillKind,
        fill: BorderFill,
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
        clip: Rectangle<i32, Physical>,
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
}

impl ViewImageCache {
    pub(super) fn layer_alpha_mask(&self, image: ImageId) -> Option<RetainedAlphaMask> {
        self.snapshots
            .borrow()
            .get(&image)?
            .layer_alpha_mask
            .clone()
    }

    pub(crate) fn new(profile: bool) -> Self {
        Self {
            snapshots: RefCell::new(HashMap::new()),
            stats: RefCell::new(CloseSnapshotStats::default()),
            profile,
        }
    }

    pub(super) fn render(
        &self,
        renderer: &mut GlesRenderer,
        image: ImageId,
        fade: f32,
        target: &SnapshotOutputSpace,
        fill_pixel: &super::upload::FillPixel,
        capture: bool,
    ) -> Option<Vec<SceneRenderElement>> {
        let elements = {
            let snapshots = self.snapshots.borrow();
            let snapshot = snapshots
                .get(&image)
                .filter(|snapshot| snapshot.has_content)?;
            let held = snapshot.relocation_from(target);
            snapshot
                .elements
                .iter()
                .map(|element| relocated(element, held, target).into_owned())
                .collect::<Vec<_>>()
        };
        if self.profile {
            let mut stats = self.stats.borrow_mut();
            stats.reused = stats.reused.saturating_add(1);
        }
        elements.iter().try_fold(Vec::with_capacity(elements.len()), |mut rendered, element| {
            if matches!(element, CachedRenderElement::Blur(effect) if effect.excluded_from(capture)) {
                return Some(rendered);
            }
            let node = element.render(renderer, target, fill_pixel, fade.clamp(0.0, 1.0));
            if node.is_none() && matches!(element, CachedRenderElement::Blur(effect) if effect.visible_on(target)) {
                return None;
            }
            rendered.extend(node);
            Some(rendered)
        })
    }

    /// retires what this output stopped drawing
    pub(super) fn finish_refresh(&self, refresh: SnapshotRefresh, space: &SnapshotOutputSpace) {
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
            if let Some(existing) = snapshots.get_mut(&owner)
                && !existing.borders_included
                && existing
                    .space
                    .as_ref()
                    .is_some_and(|held| held.owns(space.name()))
            {
                existing.replace_fills(snapshot.elements);
            }
        }
        snapshots.retain(|owner, snapshot| {
            matches!(owner, ImageId::ResizeSource(..))
                || refresh.retained.contains(owner)
                || snapshot
                    .space
                    .as_ref()
                    .is_some_and(|held| !held.owns(space.name()))
        });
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

    /// releases every image taken on an output this renderer no longer drives
    pub(crate) fn retain_outputs(&self, outputs: &[String]) {
        self.snapshots.borrow_mut().retain(|_, snapshot| {
            snapshot
                .space
                .as_ref()
                .is_none_or(|held| outputs.iter().any(|name| held.owns(name)))
        });
    }

    /// whether this view has a cached image at all, and the output space it
    /// was taken in
    pub(super) fn held_space(&self, image: ImageId) -> Option<Option<String>> {
        let snapshots = self.snapshots.borrow();
        let snapshot = snapshots.get(&image)?;
        Some(
            snapshot
                .space
                .as_ref()
                .map(|held| format!("{}@{}", held.name(), held.scale())),
        )
    }

    /// the image of one view, expressed in `target`'s output space
    pub(super) fn content_image(
        &self,
        image: ImageId,
        target: &SnapshotOutputSpace,
    ) -> CachedContentImage {
        let snapshots = self.snapshots.borrow();
        let Some(snapshot) = snapshots.get(&image) else {
            return CachedContentImage::default();
        };
        let held = snapshot.relocation_from(target);
        let (cached, content) = snapshot.resize_source_image();
        CachedContentImage {
            buffers: cached
                .iter()
                .filter_map(|element| match element {
                    CachedRenderElement::Texture { client_buffer, .. } => client_buffer.clone(),
                    _ => None,
                })
                .collect(),
            elements: cached
                .iter()
                .filter_map(|element| {
                    relocated(element, held, target).render_source_content(target.scale())
                })
                .collect(),
            content: content
                .map(|content| held.map_or(content, |held| held.relocate_rect(target, content))),
        }
    }

    /// replaces the cached content, keeping any cached borders
    pub(super) fn replace_accepted_content(
        &self,
        renderer: &GlesRenderer,
        replacement: SnapshotContentReplacement,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        let image = ImageId::View(replacement.view_id);
        self.replace_accepted_texture(renderer, image, replacement, true, resize_source);
    }

    pub(super) fn replace_accepted_whole_object(
        &self,
        renderer: &GlesRenderer,
        replacement: SnapshotContentReplacement,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        let image = ImageId::View(replacement.view_id);
        self.replace_accepted_texture(renderer, image, replacement, false, resize_source);
    }

    pub(super) fn retain_resize_source(
        &self,
        renderer: &GlesRenderer,
        generation: crate::animation::TransitionGeneration,
        replacement: SnapshotContentReplacement,
    ) {
        let image = ImageId::ResizeSource(replacement.view_id, generation);
        let exists = self.snapshots.borrow().contains_key(&image);
        if !exists {
            self.replace_accepted_texture(renderer, image, replacement, false, None);
        }
    }

    /// Original sources belong to the transition, even after their first output
    /// stops drawing it. The complete display scene supplies their lifetime.
    pub(super) fn maintain_resize_sources(&self, scene: &[crate::shell::SceneElement]) {
        let live = scene
            .iter()
            .flat_map(|element| match element {
                crate::shell::SceneElement::Projected(run) => run.elements.as_slice(),
                element => std::slice::from_ref(element),
            })
            .filter_map(|element| match element {
                crate::shell::SceneElement::Resize(resize) => {
                    Some(ImageId::ResizeSource(resize.view_id, resize.generation))
                }
                _ => None,
            })
            .collect::<HashSet<_>>();
        let mut snapshots = self.snapshots.borrow_mut();
        let before = snapshots.len();
        snapshots
            .retain(|image, _| !matches!(image, ImageId::ResizeSource(..)) || live.contains(image));
        if self.profile {
            let mut stats = self.stats.borrow_mut();
            stats.released = stats
                .released
                .saturating_add((before - snapshots.len()) as u64);
            stats.live_entries = snapshots.len();
        }
    }

    fn replace_accepted_texture(
        &self,
        renderer: &GlesRenderer,
        image: ImageId,
        replacement: SnapshotContentReplacement,
        preserve_borders: bool,
        resize_source: Option<SnapshotContentReplacement>,
    ) {
        let SnapshotContentReplacement {
            view_id: _,
            texture,
            content,
            space,
            opacity,
            radius,
        } = replacement;
        let clip = super::geometry::physical_rect_from_rounded_edges(
            content,
            space.geometry(),
            space.scale(),
        );
        let texture_size = texture.size();
        let rounding = (!radius.is_zero()).then(|| {
            let shape = Rectangle::new(
                (content.loc - space.geometry().loc).to_f64(),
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
        let mut snapshots = self.snapshots.borrow_mut();
        let existed = self.profile && snapshots.contains_key(&image);
        let borders = if preserve_borders {
            snapshots
                .get(&image)
                .into_iter()
                .flat_map(|snapshot| {
                    let held = snapshot.space.clone();
                    let space = &space;
                    snapshot.elements.iter().map(move |element| {
                        held.as_ref()
                            .filter(|held| *held != space)
                            .map_or_else(|| element.clone(), |held| element.relocated(held, space))
                    })
                })
                .filter(|element| matches!(element, CachedRenderElement::Border { .. }))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut elements = vec![CachedRenderElement::Texture {
            client_buffer: None,
            buffer,
            location: (content.loc - space.geometry().loc)
                .to_f64()
                .to_physical(space.scale()),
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
        let mut resize_source_content = None;
        let resize_source = resize_source.map(|replacement| {
            let texture_size = replacement.texture.size();
            let clip = super::geometry::physical_rect_from_rounded_edges(
                replacement.content,
                replacement.space.geometry(),
                replacement.space.scale(),
            );
            resize_source_content = Some(clip);
            vec![CachedRenderElement::Texture {
                client_buffer: None,
                buffer: TextureBuffer::from_texture(
                    renderer,
                    replacement.texture,
                    1,
                    smithay::utils::Transform::Normal,
                    None,
                ),
                location: (replacement.content.loc - replacement.space.geometry().loc)
                    .to_f64()
                    .to_physical(replacement.space.scale()),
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
            image,
            CachedSnapshot {
                elements,
                layer_alpha_mask: None,
                // a replacement texture is exactly the rectangle it is drawn
                // into, so this is also its own extent; recording it keeps the
                // crop anchored the same way whatever produced the image
                content: Some(clip),
                resize_source,
                resize_source_content,
                space: Some(space),
                has_content: true,
                borders_included: !preserve_borders,
                separate_surfaces: false,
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

impl SnapshotRefresh {
    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            entries: HashMap::new(),
            retained: HashSet::new(),
        }
    }

    pub(super) fn retain(&mut self, owner: ImageId) {
        if self.enabled {
            self.retained.insert(owner);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one cached ring needs its owner, its scene border, its output space and its four resolved shapes"
    )]
    pub(super) fn cache_border(
        &mut self,
        owner: Option<ImageId>,
        border: SceneBorder,
        space: &SnapshotOutputSpace,
        geometry: Rectangle<i32, Physical>,
        shape: Rectangle<f64, Logical>,
        radius: [f32; 4],
        ring: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        // only a ring draws through a buffer sized to its outer shape; every
        // other fill, the shadow included, draws through its own element
        let logical_size = match border.kind {
            SceneFillKind::Ring if ring.is_some() => border.shape.size,
            _ => border.geometry.size,
        };
        self.retained.insert(owner);
        let entry = self.entries.entry(owner).or_default();
        entry.space = Some(space.clone());
        entry.elements.push(CachedRenderElement::Border {
            id: border.id,
            commit: border.commit,
            kind: border.kind,
            fill: border.fill,
            geometry,
            logical_size,
            shape,
            radius,
            ring,
        });
    }

    /// Appends an admitted backdrop behind the pixels already collected for its owner.
    pub(super) fn cache_blur(
        &mut self,
        owner: Option<ImageId>,
        effect: &crate::shell::SceneBlur,
        space: &SnapshotOutputSpace,
        optimized: Option<&super::blur::PreparedOptimizedBlur>,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        let Some(entry) = self
            .entries
            .get_mut(&owner)
            .filter(|entry| entry.has_content)
        else {
            return;
        };
        entry.space = Some(space.clone());
        entry
            .elements
            .push(CachedRenderElement::Blur(Box::new(CachedBlur::new(
                effect, optimized,
            ))));
    }

    pub(super) fn cache_layer_alpha_mask(&mut self, image: ImageId, mask: RetainedAlphaMask) {
        if let Some(entry) = self
            .entries
            .get_mut(&image)
            .filter(|entry| entry.has_content)
        {
            entry.layer_alpha_mask = Some(mask);
        }
    }

    pub(super) fn cache_surface<'a>(
        &mut self,
        owner: Option<ImageId>,
        renderer: &GlesRenderer,
        elements: impl Iterator<
            Item = (
                &'a WaylandSurfaceRenderElement<GlesRenderer>,
                Point<f64, Physical>,
                Option<&'a crate::shell::SceneBlur>,
                Option<f32>,
            ),
        >,
        space: &SnapshotOutputSpace,
        optimized: Option<&super::blur::PreparedOptimizedBlur>,
        presentation: SnapshotSurfacePresentation,
    ) {
        let Some(owner) = owner.filter(|_| self.enabled) else {
            return;
        };
        self.retained.insert(owner);
        let mut cached = Vec::new();
        let mut separate_surfaces = false;
        for (element, location, effect, alpha) in elements {
            separate_surfaces |= alpha.is_some();
            if let Some(surface) = CachedRenderElement::from_surface(
                renderer,
                element,
                location,
                space.scale(),
                presentation.clip,
                presentation.rounding,
                alpha,
            ) {
                cached.push(surface);
                if let Some(effect) = effect {
                    cached.push(CachedRenderElement::Blur(Box::new(CachedBlur::new(
                        effect, optimized,
                    ))));
                }
            }
        }
        let entry = self.entries.entry(owner).or_default();
        entry.separate_surfaces |= separate_surfaces;
        entry.space = Some(space.clone());
        if !cached.is_empty() {
            entry.content = entry.content.or(presentation.content);
        }
        entry.has_content |= !cached.is_empty();
        entry.elements.extend(cached);
    }
}

/// borrows the element unchanged on its own output and clones a converted copy
/// only for the output that has to borrow it
fn relocated<'a>(
    element: &'a CachedRenderElement,
    source: Option<&SnapshotOutputSpace>,
    target: &SnapshotOutputSpace,
) -> std::borrow::Cow<'a, CachedRenderElement> {
    match source {
        Some(source) => std::borrow::Cow::Owned(element.relocated(source, target)),
        None => std::borrow::Cow::Borrowed(element),
    }
}

impl CachedRenderElement {
    /// the same element expressed in `target`'s output space
    fn relocated(&self, source: &SnapshotOutputSpace, target: &SnapshotOutputSpace) -> Self {
        match self {
            // Backdrops keep global geometry while client textures use output-local pixels.
            Self::Blur(effect) => Self::Blur(effect.clone()),
            Self::Texture {
                client_buffer,
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                rounding,
            } => Self::Texture {
                client_buffer: client_buffer.clone(),
                buffer: buffer.clone(),
                location: source.relocate_point(target, *location),
                alpha: *alpha,
                src: *src,
                size: *size,
                clip: source.relocate_rect(target, *clip),
                rounding: rounding.map(|(shape, radius, mapping)| {
                    (source.relocate_logical(target, shape), radius, mapping)
                }),
            },
            Self::Border {
                id,
                commit,
                kind,
                fill,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            } => Self::Border {
                id: id.clone(),
                commit: *commit,
                kind: *kind,
                fill: *fill,
                geometry: source.relocate_rect(target, *geometry),
                logical_size: *logical_size,
                shape: source.relocate_logical(target, *shape),
                radius: *radius,
                ring: ring.map(|(shape, radius)| (source.relocate_logical(target, shape), radius)),
            },
            Self::Solid {
                id,
                commit,
                color,
                alpha,
                clip,
                geometry,
                logical_size,
                rounding,
            } => Self::Solid {
                id: id.clone(),
                commit: *commit,
                color: *color,
                alpha: *alpha,
                clip: source.relocate_rect(target, *clip),
                geometry: source.relocate_rect(target, *geometry),
                logical_size: *logical_size,
                rounding: rounding
                    .map(|(shape, radius)| (source.relocate_logical(target, shape), radius)),
            },
        }
    }

    /// the element as a transition source: the view's own image, with no
    /// output boundary in it and at full alpha
    fn render_source_content(&self, output_scale: f64) -> Option<SceneRenderElement> {
        match self {
            Self::Texture {
                buffer,
                location,
                src,
                size,
                ..
            } => {
                let element = TextureRenderElement::from_texture_buffer(
                    *location,
                    buffer,
                    Some(1.0),
                    Some(*src),
                    Some(*size),
                    Kind::Unspecified,
                );
                // the element's own extent, so this crop removes nothing. The
                // scene element type carries the crop, not a decision to clip
                let whole = element.geometry(Scale::from(output_scale));
                CropRenderElement::from_element(element, output_scale, whole).map(Into::into)
            }
            Self::Solid {
                id,
                commit,
                color,
                geometry,
                ..
            } => Some(
                SolidColorRenderElement::new(
                    id.clone(),
                    *geometry,
                    *commit,
                    *color,
                    Kind::Unspecified,
                )
                .into(),
            ),
            Self::Border { .. } | Self::Blur(_) => None,
        }
    }

    fn from_surface(
        renderer: &GlesRenderer,
        element: &WaylandSurfaceRenderElement<GlesRenderer>,
        location: Point<f64, Physical>,
        output_scale: f64,
        clip: Rectangle<i32, Physical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
        alpha: Option<f32>,
    ) -> Option<Self> {
        let geometry = element.geometry(output_scale.into());
        let alpha = alpha.unwrap_or_else(|| element.alpha());
        match element.texture() {
            WaylandSurfaceTexture::Texture(texture) => {
                let scale = buffer_scale(element, texture);
                let transform = element.transform();
                let size = element.view().dst;
                // TextureRenderElement applies the transform relative to its destination size
                let src = element.src().to_logical(
                    f64::from(scale),
                    transform,
                    &size.to_f64().to_buffer(f64::from(scale), transform),
                );
                Some(Self::Texture {
                    // the imported texture alone cannot prevent client buffer reuse
                    client_buffer: Some(element.buffer().clone()),
                    buffer: TextureBuffer::from_texture(
                        renderer,
                        texture.clone(),
                        scale,
                        transform,
                        None,
                    ),
                    location,
                    alpha,
                    src,
                    size,
                    clip,
                    rounding: rounding.map(|(shape, radius)| {
                        (shape, radius, TextureRoundingMapping::from_surface(element))
                    }),
                })
            }
            WaylandSurfaceTexture::SolidColor(color) => Some(Self::Solid {
                id: element.id().clone(),
                commit: element.current_commit(),
                color: *color,
                alpha,
                clip,
                geometry,
                logical_size: element.view().dst,
                rounding,
            }),
        }
    }

    fn render(
        &self,
        renderer: &mut GlesRenderer,
        target: &SnapshotOutputSpace,
        fill_pixel: &super::upload::FillPixel,
        fade: f32,
    ) -> Option<SceneRenderElement> {
        let output_scale = target.scale();
        match self {
            Self::Blur(effect) => effect.render(renderer, target, fade),
            Self::Texture {
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                rounding,
                ..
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
                    let rounded = RoundedTextureRenderElement::from_snapshot(
                        element,
                        output_scale,
                        *shape,
                        *radius,
                        *mapping,
                        shader,
                    );
                    return CropRenderElement::from_element(rounded, output_scale, *clip)
                        .map(Into::into);
                }
                CropRenderElement::from_element(element, output_scale, *clip).map(Into::into)
            }
            Self::Border {
                id,
                commit,
                kind,
                fill,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            } => {
                let fill = fill.scaled(fade).relative_to(target.geometry().loc);
                // a held image and the fills around it are one object, so the
                // shadow behind a closing window is re-rendered beside it
                // rather than baked into the texture
                if let SceneFillKind::Shadow {
                    reach,
                    power,
                    radius: shape_radius,
                } = kind
                {
                    // a shadow stores its hole where a ring stores its content
                    let (hole, hole_radius) = ring.unwrap_or_default();
                    return shadow_shader(renderer)
                        .zip(
                            fill_pixel
                                .element(renderer, geometry.loc.to_f64(), *logical_size)
                                .ok(),
                        )
                        .map(|(shader, inner)| {
                            ShadowRenderElement::new(
                                inner,
                                id.clone(),
                                *commit,
                                fill,
                                *geometry,
                                *shape,
                                fitted_radius(*shape_radius, shape.size),
                                hole,
                                hole_radius,
                                *reach as f32,
                                f32::from(*power),
                                output_scale,
                                shader,
                            )
                            .into()
                        });
                }
                if let Some((inner_shape, inner_radius)) = ring
                    && let (_, _, Some(shader)) = shaders(renderer)
                    && let Ok(inner) =
                        fill_pixel.element(renderer, geometry.loc.to_f64(), *logical_size)
                {
                    return Some(
                        RoundedBorderRenderElement::new(
                            inner,
                            id.clone(),
                            *commit,
                            fill,
                            *geometry,
                            *shape,
                            *inner_shape,
                            *radius,
                            *inner_radius,
                            output_scale,
                            shader,
                        )
                        .into(),
                    );
                }
                if ring.is_some() {
                    return None;
                }
                if (radius.iter().any(|radius| *radius > 0.0) || !fill.is_solid())
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) =
                        fill_pixel.element(renderer, geometry.loc.to_f64(), *logical_size)
                {
                    return Some(
                        RoundedColorRenderElement::new(
                            inner,
                            id.clone(),
                            *commit,
                            fill,
                            *geometry,
                            *shape,
                            *radius,
                            output_scale,
                            shader,
                        )
                        .into(),
                    );
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        *geometry,
                        *commit,
                        fill.solid_color(),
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
                clip,
                geometry,
                logical_size,
                rounding,
            } => {
                if let Some((shape, radius)) = rounding
                    && let (_, Some(shader), _) = shaders(renderer)
                    && let Ok(inner) =
                        fill_pixel.element(renderer, geometry.loc.to_f64(), *logical_size)
                {
                    let rounded = RoundedColorRenderElement::new(
                        inner,
                        id.clone(),
                        *commit,
                        BorderFill::solid(*color * *alpha * fade),
                        *geometry,
                        *shape,
                        *radius,
                        output_scale,
                        shader,
                    );
                    return CropRenderElement::from_element(
                        super::FillRenderElement::RoundedColor(rounded),
                        output_scale,
                        *clip,
                    )
                    .map(Into::into);
                }
                Some(
                    SolidColorRenderElement::new(
                        id.clone(),
                        geometry.intersection(*clip)?,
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
    use super::{
        CachedRenderElement, CachedSnapshot, Color32F, CommitCounter, Id, SceneRenderElement,
        SnapshotOutputSpace, ViewImageCache,
    };
    use crate::{desktop::ViewId, shell::ImageId};
    use smithay::utils::Rectangle;

    #[test]
    fn cached_square_ring_keeps_its_hole_and_border() {
        use smithay::backend::{
            allocator::Fourcc,
            renderer::{Bind, ExportMem, Offscreen, damage::OutputDamageTracker},
        };
        use smithay::utils::Transform;

        let _gpu = crate::rendering::RASTER_GPU.lock().expect("GPU test lock");
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            return;
        };
        let cached = CachedRenderElement::Border {
            id: Id::new(),
            commit: CommitCounter::default(),
            kind: crate::shell::SceneFillKind::Ring,
            fill: crate::shell::BorderFill::solid([1.0, 0.0, 0.0, 1.0].into()),
            geometry: Rectangle::new((4, 4).into(), (24, 24).into()),
            logical_size: (24, 24).into(),
            shape: Rectangle::new((4.0, 4.0).into(), (24.0, 24.0).into()),
            radius: [0.0; 4],
            ring: Some((
                Rectangle::new((8.0, 8.0).into(), (16.0, 16.0).into()),
                [0.0; 4],
            )),
        };
        let space = SnapshotOutputSpace::new("test", Rectangle::from_size((32, 32).into()), 1.0);
        let element = cached
            .render(
                &mut renderer,
                &space,
                &crate::rendering::upload::FillPixel::new(),
                1.0,
            )
            .expect("square ring must survive a retained image");
        let mut target: smithay::backend::renderer::gles::GlesTexture = renderer
            .create_buffer(Fourcc::Abgr8888, (32, 32).into())
            .expect("raster target");
        let mut framebuffer = renderer.bind(&mut target).expect("bind raster target");
        OutputDamageTracker::new((32, 32), 1.0, Transform::Normal)
            .render_output(
                &mut renderer,
                &mut framebuffer,
                0,
                &[element],
                [0.0, 1.0, 0.0, 1.0],
            )
            .expect("draw square ring")
            .sync
            .wait()
            .expect("raster fence");
        let mapping = renderer
            .copy_framebuffer(
                &framebuffer,
                Rectangle::from_size((32, 32).into()),
                Fourcc::Abgr8888,
            )
            .expect("read square ring");
        let pixels = renderer.map_texture(&mapping).expect("map square ring");
        assert_eq!(&pixels[(16 * 32 + 16) * 4..][..4], &[0, 255, 0, 255]);
        assert_eq!(&pixels[(16 * 32 + 5) * 4..][..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn a_cached_element_keeps_no_opacity_of_its_own_in_a_transition_source() {
        let opaque_red = Color32F::new(1.0, 0.0, 0.0, 1.0);
        let cached = CachedRenderElement::Solid {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: opaque_red,
            alpha: 0.78,
            clip: Rectangle::new((0, 0).into(), (10, 10).into()),
            geometry: Rectangle::new((0, 0).into(), (10, 10).into()),
            logical_size: (10, 10).into(),
            rounding: None,
        };

        let rendered = cached
            .render_source_content(1.0)
            .expect("a solid cached element renders as a transition source");
        let SceneRenderElement::Solid(solid) = rendered else {
            panic!("a solid cached element renders as a solid scene element");
        };
        assert_eq!(
            solid.color(),
            opaque_red,
            "the stored 0.78 must not reach the transition source"
        );
    }

    #[test]
    fn unplugging_an_output_releases_the_images_it_took() {
        let space = |name: &str, x| {
            SnapshotOutputSpace::new(
                name,
                Rectangle::new((x, 0).into(), (2560, 1440).into()),
                1.0,
            )
        };
        let cache = ViewImageCache::new(false);
        let (stays, goes) = (
            ImageId::View(ViewId::for_test(1)),
            ImageId::View(ViewId::for_test(2)),
        );
        {
            let mut snapshots = cache.snapshots.borrow_mut();
            for (image, name, x) in [(stays, "HL-1", 0), (goes, "HL-2", 2560)] {
                snapshots.insert(
                    image,
                    CachedSnapshot {
                        space: Some(space(name, x)),
                        has_content: true,
                        ..CachedSnapshot::default()
                    },
                );
            }
        }

        cache.retain_outputs(&["HL-1".to_owned()]);
        let snapshots = cache.snapshots.borrow();
        assert!(snapshots.contains_key(&stays));
        assert!(!snapshots.contains_key(&goes));
    }

    #[test]
    fn zoom_close_and_resize_keep_distinct_accepted_representations() {
        let pose = Rectangle::new((40, 40).into(), (100, 100).into());
        let slot = Rectangle::new((0, 0).into(), (200, 200).into());
        let mut snapshot = CachedSnapshot {
            elements: Vec::new(),
            content: Some(pose),
            resize_source: Some(Vec::new()),
            resize_source_content: Some(slot),
            ..CachedSnapshot::default()
        };
        assert_eq!(snapshot.resize_source_image().1, Some(slot));

        snapshot.resize_source = None;
        snapshot.resize_source_content = None;
        assert_eq!(snapshot.resize_source_image().1, Some(pose));
    }
}
