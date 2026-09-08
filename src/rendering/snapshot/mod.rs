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
    utils::{Logical, Physical, Point, Rectangle, Scale, Size},
};

use crate::{
    desktop::ViewId,
    shell::{BorderFill, ImageId, SceneBorder, SceneFillKind},
};

mod space;

pub(super) use space::SnapshotOutputSpace;

use super::{
    SceneRenderElement,
    rounding::{
        RoundedBorderRenderElement, RoundedColorRenderElement, RoundedTextureRenderElement,
        TextureRoundingMapping, fitted_radius, shaders, shadow_shader, will_clip,
    },
    shadow::ShadowRenderElement,
};

/// One renderer's image of each managed view, as the last frame drew it.
///
/// It belongs to the renderer rather than to an output, and every output that
/// renderer drives shares it. A window carried across a monitor seam is drawn
/// on both sides from this one image; each entry records the output space it
/// was taken in, and an output asking for it elsewhere relocates it first.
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
    /// Where this frame's window content rectangle sits, before the output
    /// boundary is applied to it.
    ///
    /// It is not the extent of what was drawn: a client that draws its own
    /// shadow commits a surface tree larger than its window on every side, and
    /// the two origins then differ by that margin. See
    /// [`CachedSnapshot::content`].
    pub(super) content: Option<Rectangle<i32, Physical>>,
    pub(super) rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
}

/// One renderer image of one view, ready to be cropped into a transition
/// source.
#[derive(Default)]
pub(super) struct CachedContentImage {
    pub(super) elements: Vec<SceneRenderElement>,
    /// Where the window's content rectangle sat in the frame `elements` came
    /// from, in the asking output's space. Absent when nothing recorded it, and
    /// the crop then falls back to the elements' own extent.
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
    /// Where the view's content rectangle sat in the frame `elements` were
    /// drawn from.
    ///
    /// A transition source is cropped out of this image, and the crop belongs
    /// at the window, not at the corner of whatever the client committed. A
    /// client that draws its own shadow - GTK, Chromium, and every other CSD
    /// toolkit - hangs that shadow outside its window geometry on all four
    /// sides, so the elements' merged extent starts above and to the left of
    /// the window and cannot stand in for it.
    content: Option<Rectangle<i32, Physical>>,
    resize_source: Option<Vec<CachedRenderElement>>,
    /// [`Self::content`] for `resize_source`, which is a different rectangle
    /// whenever the two lists are: a whole-object opening publishes the pose it
    /// was drawn at, while the copy a resize samples is the slot behind it.
    resize_source_content: Option<Rectangle<i32, Physical>>,
    /// The output space `elements` are expressed in.
    ///
    /// One image belongs to one output, because that is the frame it was taken
    /// from. Every consumer either renders it there or relocates it first.
    space: Option<SnapshotOutputSpace>,
    has_content: bool,
    /// True when the content element already contains the border, which is how
    /// a whole-object opening publishes itself. Such a snapshot must not also
    /// take the frame's separate border elements, or it draws them twice.
    borders_included: bool,
}

impl CachedSnapshot {
    /// The space this image has to be converted from to reach `target`, or
    /// `None` when it is already expressed there.
    fn relocation_from<'a>(
        &'a self,
        target: &SnapshotOutputSpace,
    ) -> Option<&'a SnapshotOutputSpace> {
        self.space.as_ref().filter(|held| *held != target)
    }

    /// The list a resize samples, with the rectangle it is anchored at.
    ///
    /// The dedicated copy exists because the close presentation carries its own
    /// alpha, which a resize applying its interpolated opacity would fade
    /// twice. Its anchor travels with it: the two lists can describe different
    /// rectangles, so taking one list's pixels with the other's origin would
    /// crop the image somewhere it never was.
    fn resize_source_image(&self) -> (&[CachedRenderElement], Option<Rectangle<i32, Physical>>) {
        self.resize_source
            .as_deref()
            .map_or((self.elements.as_slice(), self.content), |dedicated| {
                (dedicated, self.resize_source_content)
            })
    }

    /// Replaces the cached shaped fills, keeping each on the side of the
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
        geometry: Rectangle<i32, Physical>,
        logical_size: Size<i32, Logical>,
        rounding: Option<(Rectangle<f64, Logical>, [f32; 4])>,
    },
}

impl ViewImageCache {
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
        white: &smithay::backend::renderer::element::memory::MemoryRenderBuffer,
    ) -> Option<Vec<SceneRenderElement>> {
        let snapshots = self.snapshots.borrow();
        let snapshot = snapshots
            .get(&image)
            .filter(|snapshot| snapshot.has_content)?;
        if self.profile {
            let mut stats = self.stats.borrow_mut();
            stats.reused = stats.reused.saturating_add(1);
        }
        let held = snapshot.relocation_from(target);
        Some(
            snapshot
                .elements
                .iter()
                .filter_map(|element| {
                    relocated(element, held, target).render(
                        renderer,
                        target.scale(),
                        white,
                        fade.clamp(0.0, 1.0),
                    )
                })
                .collect(),
        )
    }

    /// Retires what this output stopped drawing.
    ///
    /// Only this output's images are this frame's to retire. Every output
    /// renders its own frame, so a desktop where two of them are animating at
    /// once - which is what a window crossing the seam produces - would
    /// otherwise have each pass discard the other's images and leave every
    /// transition on the far monitor with nothing to sample.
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
            // Borders with no content of their own. The view is drawn from a
            // transition's accepted texture this frame rather than from its
            // live surface, so its content is already in the map and only the
            // border is missing - and discarding the entry is what left a
            // window closed mid-resize with no border at all.
            //
            // Only the output that owns the image may replace its ring: a
            // border cached on the far side of a seam is expressed in that
            // monitor's space, and installing it here would draw the ring at
            // the other output's offset and density.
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
            refresh.retained.contains(owner)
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

    /// Releases every image taken on an output this renderer no longer drives.
    ///
    /// Retirement is otherwise the owning output's own frame, and an output
    /// that has been unplugged has no more frames: without this its images
    /// would be exempt from every other output's retirement for the rest of
    /// the session.
    pub(crate) fn retain_outputs(&self, outputs: &[String]) {
        self.snapshots.borrow_mut().retain(|_, snapshot| {
            snapshot
                .space
                .as_ref()
                .is_none_or(|held| outputs.iter().any(|name| held.owns(name)))
        });
    }

    /// Whether this view has a cached image at all, and the output space it
    /// was taken in.
    ///
    /// Purely diagnostic. A resize that cannot build its source frame on one
    /// output has exactly two possible causes - the store holds nothing for
    /// the view, or it holds something that would not relocate - and they lead
    /// to different fixes. The warning that reports the failure cannot
    /// distinguish them without this.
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

    /// The image of one view, expressed in `target`'s output space.
    ///
    /// A window that is travelling across a monitor seam is asked for on both
    /// outputs, and the frame it was cached from was drawn on only one of
    /// them, so the image is relocated into the asking output's space before
    /// it is rendered.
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
        // Always the whole texture. It is the accepted size for an ordinary
        // content replacement and larger than the destination whenever the
        // presentation scales one whole object into it - a zoom opening, or a
        // resize still carrying an opening's transform. Deriving the source
        // from the destination instead sampled the top-left corner of the
        // window at 1:1 in the second case.
        let mut snapshots = self.snapshots.borrow_mut();
        let image = ImageId::View(view_id);
        let existed = self.profile && snapshots.contains_key(&image);
        let borders = if preserve_borders {
            snapshots
                .get(&image)
                .into_iter()
                .flat_map(|snapshot| {
                    let held = snapshot.space.clone();
                    let space = &space;
                    snapshot.elements.iter().map(move |element| {
                        // The border a previous frame cached belongs to that
                        // frame's output. A window carried across the seam
                        // replaces its content from the other one, so the ring
                        // has to move with it or it is drawn at the old
                        // monitor's offset and density.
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
            image,
            CachedSnapshot {
                elements,
                // A replacement texture is exactly the rectangle it is drawn
                // into, so this is also its own extent; recording it keeps the
                // crop anchored the same way whatever produced the image.
                content: Some(clip),
                resize_source,
                resize_source_content,
                space: Some(space),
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

impl SnapshotRefresh {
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
        // Only a ring draws through a buffer sized to its outer shape; every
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

    pub(super) fn cache_surface<'a>(
        &mut self,
        owner: Option<ImageId>,
        renderer: &GlesRenderer,
        elements: impl Iterator<Item = &'a WaylandSurfaceRenderElement<GlesRenderer>>,
        space: &SnapshotOutputSpace,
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
                    space.scale(),
                    presentation.clip,
                    presentation.rounding,
                )
            })
            .collect::<Vec<_>>();
        let entry = self.entries.entry(owner).or_default();
        entry.space = Some(space.clone());
        if !cached.is_empty() {
            entry.content = entry.content.or(presentation.content);
        }
        entry.has_content |= !cached.is_empty();
        entry.elements.extend(cached);
    }
}

/// Borrows the element unchanged on its own output and clones a converted copy
/// only for the output that has to borrow it.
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
    /// The same element expressed in `target`'s output space.
    ///
    /// Only the coordinates move: the texture, its buffer-space mapping and
    /// every logical size are output-independent, so a relocated element draws
    /// the same pixels at the same logical size on the other monitor.
    fn relocated(&self, source: &SnapshotOutputSpace, target: &SnapshotOutputSpace) -> Self {
        match self {
            Self::Texture {
                buffer,
                location,
                alpha,
                src,
                size,
                clip,
                rounding,
            } => Self::Texture {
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
                geometry,
                logical_size,
                rounding,
            } => Self::Solid {
                id: id.clone(),
                commit: *commit,
                color: *color,
                alpha: *alpha,
                geometry: source.relocate_rect(target, *geometry),
                logical_size: *logical_size,
                rounding: rounding
                    .map(|(shape, radius)| (source.relocate_logical(target, shape), radius)),
            },
        }
    }

    /// The view's own image, with no output boundary in it.
    ///
    /// A transition source is an image of one view, and the clip an entry
    /// carries is a property of the monitor that happened to draw the frame -
    /// which is why relocating an entry relocates that clip along with it. The
    /// texture is the client's whole buffer, so honouring the clip here does
    /// not save any work; it only deletes the part of the window that was over
    /// the seam, on both the entry taken there and any copy borrowed from it.
    /// The caller crops to the rectangle it actually asked for. Cropping stays
    /// in [`Self::render`], where the image has to look like what was on
    /// screen.
    /// The element as a transition source, at full alpha.
    ///
    /// The stored alpha is the window's configured opacity, baked in when the
    /// element was cached from the live scene surface. This image's one
    /// consumer is the resize element, which applies the transition's own
    /// interpolated opacity, so carrying the stored alpha here composites that
    /// opacity twice: a window at 0.78 measured 0.78 squared for the length of
    /// every resize animation and snapped back to 0.78 when it settled, which
    /// is a window visibly changing opacity whenever it moves.
    ///
    /// The dedicated `resize_source` copy is already opaque, so this changes
    /// nothing there and corrects only the fallback - an entry cached the
    /// ordinary way by `cache_surface`, which never sets that copy. Close and
    /// minimize images keep their own alpha through `render`, a different path
    /// that is deliberately not this one.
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
                // The element's own extent, so this crop removes nothing. The
                // scene element type carries the crop, not a decision to clip.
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
                kind,
                fill,
                geometry,
                logical_size,
                shape,
                radius,
                ring,
            } => {
                // A held image and the fills around it are one object, so the
                // shadow behind a closing window is re-rendered beside it
                // rather than baked into the texture
                if let SceneFillKind::Shadow {
                    reach,
                    power,
                    radius: shape_radius,
                } = kind
                {
                    // A shadow stores its hole where a ring stores its content
                    let (hole, hole_radius) = ring.unwrap_or_default();
                    return shadow_shader(renderer)
                        .zip(
                            smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement::from_buffer(
                                renderer,
                                geometry.loc.to_f64(),
                                white,
                                None,
                                Some(Rectangle::from_size((1.0, 1.0).into())),
                                Some(*logical_size),
                                Kind::Unspecified,
                            )
                            .ok(),
                        )
                        .map(|(shader, inner)| {
                            ShadowRenderElement::new(
                                inner,
                                id.clone(),
                                *commit,
                                fill.scaled(fade),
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
                        fill.scaled(fade),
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
                if (radius.iter().any(|radius| *radius > 0.0) || !fill.is_solid())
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
                        fill.scaled(fade),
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
                        fill.solid_color() * fade,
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
                        BorderFill::solid(*color * *alpha * fade),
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
    use super::{
        CachedRenderElement, CachedSnapshot, Color32F, CommitCounter, Id, SceneRenderElement,
        SnapshotOutputSpace, ViewImageCache,
    };
    use crate::{desktop::ViewId, shell::ImageId};
    use smithay::utils::Rectangle;

    /// A cached element carries the window's configured opacity, because that
    /// is what the live scene surface was drawn with. Its one consumer is the
    /// resize element, which applies the transition's interpolated opacity
    /// itself, so carrying it through composites that opacity twice.
    ///
    /// Measured before the fix: a window at 0.78 composited at 0.78 squared for
    /// the length of every resize animation and snapped back to 0.78 when it
    /// settled - a window that visibly changes opacity whenever it moves, which
    /// took a long investigation to attribute because both endpoints are
    /// correct and only a frame taken mid-animation shows it.
    #[test]
    fn a_cached_element_keeps_no_opacity_of_its_own_in_a_transition_source() {
        let opaque_red = Color32F::new(1.0, 0.0, 0.0, 1.0);
        let cached = CachedRenderElement::Solid {
            id: Id::new(),
            commit: CommitCounter::default(),
            color: opaque_red,
            alpha: 0.78,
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

    /// Images are retired by the output that took them, on its own frame. An
    /// output that has been unplugged has no more frames, so without this its
    /// images would stay exempt from every other output's retirement for the
    /// rest of the session.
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

    /// A resize samples the opaque copy when one exists, and that copy's own
    /// anchor with it. The two lists can describe different rectangles - a
    /// whole-object opening publishes the pose it was drawn at while the copy
    /// is the slot behind it - so taking one list's pixels with the other's
    /// origin would crop the image somewhere it never was.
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
