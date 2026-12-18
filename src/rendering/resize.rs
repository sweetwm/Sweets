use std::collections::HashSet;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, Offscreen, Texture,
            damage::OutputDamageTracker,
            element::{Kind, utils::CropRenderElement},
            gles::{GlesRenderer, GlesTexture},
            sync::SyncPoint,
        },
    },
    utils::{Buffer, Logical, Rectangle, Size, Transform},
};
use tracing::{debug, warn};

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    shell::{FrozenResizeContent, SceneResize, SceneViewImage},
};

use super::{
    SceneOutput, SceneRenderElement,
    animation_snapshot::{
        AnimationSnapshotCache, AnimationSnapshotError, AnimationSnapshotRole,
        CachedAnimationSnapshotRequest, SceneAnimationSnapshotRequest, SnapshotRenderError,
        SnapshotResultContext,
    },
    geometry::physical_rect_from_rounded_edges,
    rounding::{RoundedTextureRenderElement, TextureRoundingMapping, fitted_radius, shaders},
    snapshot::ViewImageCache,
};

struct PendingResizeTexture {
    owns_content: bool,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    crop: Rectangle<i32, Logical>,
    space: super::snapshot::SnapshotOutputSpace,
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

struct AcceptedResizeTexture {
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    crop: Rectangle<i32, Logical>,
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

struct ResizeEntry {
    key: ResizeEntryKey,
    source_unavailable: bool,
    source: Option<GlesTexture>,
    accepted: Option<AcceptedResizeTexture>,
    pending: Option<PendingResizeTexture>,
}

/// one transition on one output. A resize that crosses the seam is prepared
/// once per output, because each holds the window's pixels at its own scale
#[derive(Clone, Eq, Hash, PartialEq)]
struct ResizeEntryKey {
    view_id: ViewId,
    generation: TransitionGeneration,
    output_name: String,
}

#[derive(Default)]
pub(super) struct ResizeRenderCache {
    entries: Vec<ResizeEntry>,
    /// every transition this cache has asked the snapshot store about
    attempted: HashSet<ResizeEntryKey>,
    live: HashSet<ResizeEntryKey>,
    failed: bool,
}

impl ResizeRenderCache {
    /// only this output's liveness is forgotten. Another output may be part
    /// way through the same transition, and its entry is not this frame's to
    /// retire
    pub(super) fn begin_frame(&mut self, output_name: &str) {
        self.discard_pending(output_name);
        self.live.retain(|key| key.output_name != output_name);
        self.failed = false;
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        views: &ViewImageCache,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> TransitionRenderOutcome {
        let key = entry_key(resize, output);
        // A crossing can leave this output while its per-output cache still
        // retains an earlier texture. Capture shares the scene's admission;
        // that retained texture cannot resurrect a departed participant.
        if !self.reaches(resize, output) {
            return TransitionRenderOutcome::Absent;
        }
        if output.target != super::RenderTarget::Display {
            if output.target == (super::RenderTarget::Projection { display: true }) {
                return if self.failed {
                    TransitionRenderOutcome::Failed
                } else {
                    TransitionRenderOutcome::from_accepted(
                        self.render_pending(renderer, &key, output),
                    )
                };
            }
            return TransitionRenderOutcome::from_accepted(
                self.render_accepted(renderer, &key, output),
            );
        }
        self.live.insert(key.clone());
        let prepared = self.prepare(renderer, snapshots, views, resize, output, &key);
        self.attempted.insert(key);
        match prepared {
            Ok(element) => TransitionRenderOutcome::Element(Box::new(element)),
            Err(error) => {
                self.failed = true;
                warn!(
                    view = ?resize.view_id,
                    generation = resize.generation.get(),
                    output = output.name,
                    source = ?resize.source_outer,
                    outputs = ?resize.outputs,
                    cached_image = ?views.held_space(resize.view_id.into()),
                    %error,
                    "window resize animation fell back to the ready presentation"
                );
                TransitionRenderOutcome::Failed
            }
        }
    }

    fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        views: &ViewImageCache,
        resize: &SceneResize,
        output: SceneOutput<'_>,
        key: &ResizeEntryKey,
    ) -> Result<SceneRenderElement, ResizeRenderError> {
        if resize.geometry_content.size.0 <= 0 || resize.geometry_content.size.1 <= 0 {
            return Err(ResizeRenderError::InvalidGeometry);
        }
        if !resize.radius.is_zero() && shaders(renderer).0.is_none() {
            return Err(ResizeRenderError::Shader);
        }
        let entry_index = self.entries.iter().position(|entry| entry.key == *key);
        let index = if let Some(index) = entry_index {
            index
        } else {
            let mut source_unavailable = false;
            let source = match resize
                .samples_source_frame()
                .then(|| self.prepare_source(renderer, snapshots, views, resize, output))
                .transpose()
            {
                Ok(source) => source,
                Err(error) => {
                    debug!(
                        view = ?resize.view_id,
                        generation = resize.generation.get(),
                        output = output.name,
                        %error,
                        "resize animating from its destination frame; no source image exists"
                    );
                    source_unavailable = true;
                    None
                }
            };
            if let Some(source) = &source {
                views.retain_resize_source(
                    renderer,
                    resize.generation,
                    super::snapshot::SnapshotContentReplacement {
                        view_id: resize.view_id,
                        texture: source.clone(),
                        content: Rectangle::new(
                            resize.source_content.location.into(),
                            resize.source_content.size.into(),
                        ),
                        space: output.into(),
                        opacity: 1.0,
                        radius: sweets_config::CornerRadius::default(),
                    },
                );
            }
            self.entries.push(ResizeEntry {
                source_unavailable,
                key: key.clone(),
                source,
                accepted: None,
                pending: None,
            });
            self.entries.len() - 1
        };

        // SHM imports can overwrite the source texture even while its buffer is leased
        let destination = match prepare_destination(renderer, snapshots, resize, output) {
            Ok(texture) => Some(texture),
            Err(error) => {
                debug!(
                    view = ?resize.view_id,
                    generation = resize.generation.get(),
                    output = output.name,
                    %error,
                    "resize destination frame is not committed yet"
                );
                None
            }
        };

        let frozen = match resize.frozen_content {
            FrozenResizeContent::Source if !self.entries[index].source_unavailable => self.entries
                [index]
                .source
                .as_ref()
                .ok_or(ResizeRenderError::MissingSourceFrame)?,
            // only here is the destination actually submitted, so only here may
            // its absence fail the round
            FrozenResizeContent::Source | FrozenResizeContent::Destination => destination
                .as_ref()
                .ok_or(ResizeRenderError::MissingDestinationFrame)?,
        };
        let content = Rectangle::new(
            resize.geometry_content.location.into(),
            resize.geometry_content.size.into(),
        );
        let crop = Rectangle::new(
            resize.crop_content.location.into(),
            resize.crop_content.size.into(),
        );
        let physical_crop = physical_rect_from_rounded_edges(crop, output.geometry, output.scale);
        let logical_extension = if self.entries[index].source_unavailable {
            let over = |source: i32, target: i32| source.saturating_sub(target).max(0);
            over(resize.source_content.size.0, resize.target_content.size.0).max(over(
                resize.source_content.size.1,
                resize.target_content.size.1,
            ))
        } else {
            resize.edge_extension()
        };
        let extension = (f64::from(logical_extension) * output.scale).ceil() as i32;
        let (texture, _sync) =
            render_frozen_content(renderer, frozen, physical_crop.size, extension)?;
        self.entries[index].pending = Some(PendingResizeTexture {
            owns_content: resize.outputs.paced_by(output.name),
            texture: texture.clone(),
            content,
            crop,
            space: output.into(),
            opacity: resize.opacity,
            radius: resize.radius,
        });
        resize_texture_element(
            renderer,
            texture,
            content,
            resize.opacity,
            resize.radius,
            output,
            None,
        )
        .ok_or(ResizeRenderError::Shader)
    }

    /// the image of where this window came from
    fn prepare_source(
        &self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        views: &ViewImageCache,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> Result<GlesTexture, ResizeRenderError> {
        let accepted = self
            .entries
            .iter()
            .filter(|entry| {
                entry.key.view_id == resize.view_id && entry.key.output_name == output.name
            })
            .filter_map(|entry| entry.accepted.as_ref())
            .find(|accepted| {
                accepted.crop
                    == Rectangle::new(
                        resize.source_content.location.into(),
                        resize.source_content.size.into(),
                    )
            })
            .map(|accepted| accepted.texture.clone());
        if let Some(accepted) = accepted {
            return Ok(accepted);
        }
        let original = views.content_image(
            crate::shell::ImageId::ResizeSource(resize.view_id, resize.generation),
            &output.into(),
        );
        let image = if original.elements.is_empty() {
            views.content_image(resize.view_id.into(), &output.into())
        } else {
            original
        };
        if image.elements.is_empty()
            && let Some(borrowed) = self.sibling_source_frame(resize, output.name)
        {
            return Ok(borrowed);
        }
        let descriptor = snapshot_descriptor(
            resize,
            AnimationSnapshotRole::Source,
            resize.source_outer,
            resize.source_content,
            0,
            output,
        );
        let prepared = snapshots
            .prepare_cached(renderer, descriptor, image)
            .map(|snapshot| snapshot.ordered_texture().clone())
            .map_err(ResizeRenderError::SourceSnapshot);
        if prepared.is_err() {
            debug!(
                view = ?resize.view_id,
                generation = resize.generation.get(),
                output = output.name,
                requested_crop = ?resize.source_content,
                output_bounds = ?output.geometry,
                cached_image = ?views.held_space(resize.view_id.into()),
                accepted_crops = ?self.entries.iter()
                    .filter(|entry| entry.key.view_id == resize.view_id)
                    .filter_map(|entry| entry.accepted.as_ref().map(|accepted| (
                        entry.key.output_name.as_str(), entry.key.generation.get(), accepted.crop,
                    )))
                    .collect::<Vec<_>>(),
                "resize source handoff has no matching accepted crop"
            );
        }
        prepared
    }

    /// true while this output draws any part of the resize
    fn reaches(&self, resize: &SceneResize, output: SceneOutput<'_>) -> bool {
        let drawn = Rectangle::new(
            resize.geometry_outer.location.into(),
            resize.geometry_outer.size.into(),
        );
        drawn.intersection(output.geometry).is_some()
    }

    /// the source frame another output already prepared for this transition
    fn sibling_source_frame(&self, resize: &SceneResize, output_name: &str) -> Option<GlesTexture> {
        self.entries
            .iter()
            .find(|entry| {
                is_sibling_source(&entry.key, resize.view_id, resize.generation, output_name)
                    && entry.source.is_some()
            })
            .and_then(|entry| entry.source.clone())
    }

    fn render_pending(
        &self,
        renderer: &mut GlesRenderer,
        key: &ResizeEntryKey,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let pending = self
            .entries
            .iter()
            .find(|entry| entry.key == *key)?
            .pending
            .as_ref()?;
        resize_texture_element(
            renderer,
            pending.texture.clone(),
            pending.content,
            pending.opacity,
            pending.radius,
            output,
            None,
        )
    }

    fn render_accepted(
        &self,
        renderer: &mut GlesRenderer,
        key: &ResizeEntryKey,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let accepted = self.accepted(key)?;
        resize_texture_element(
            renderer,
            accepted.texture.clone(),
            accepted.content,
            accepted.opacity,
            accepted.radius,
            output,
            None,
        )
    }

    pub(super) fn capture_pending(&self, resize: &SceneResize, output: SceneOutput<'_>) -> bool {
        self.reaches(resize, output) && self.accepted(&entry_key(resize, output)).is_none()
    }

    fn accepted(&self, key: &ResizeEntryKey) -> Option<&AcceptedResizeTexture> {
        self.entries
            .iter()
            .find(|entry| entry.key == *key)?
            .accepted
            .as_ref()
    }

    pub(super) fn accept_output(
        &mut self,
        renderer: &GlesRenderer,
        views: &ViewImageCache,
        output_name: &str,
    ) {
        for entry in &mut self.entries {
            if entry.key.output_name != output_name {
                continue;
            }
            let Some(pending) = entry.pending.take() else {
                continue;
            };
            let replacement = super::snapshot::SnapshotContentReplacement {
                view_id: entry.key.view_id,
                texture: pending.texture.clone(),
                content: pending.content,
                space: pending.space.clone(),
                opacity: pending.opacity,
                radius: pending.radius,
            };
            let resize_source = (pending.crop != pending.content).then(|| {
                super::snapshot::SnapshotContentReplacement {
                    view_id: entry.key.view_id,
                    texture: pending.texture.clone(),
                    content: pending.crop,
                    space: pending.space.clone(),
                    opacity: 1.0,
                    radius: sweets_config::CornerRadius::default(),
                }
            });
            if pending.owns_content {
                views.replace_accepted_content(renderer, replacement, resize_source);
            }
            entry.accepted = Some(AcceptedResizeTexture {
                texture: pending.texture,
                content: pending.content,
                crop: pending.crop,
                opacity: pending.opacity,
                radius: pending.radius,
            });
        }
    }

    pub(super) fn discard_pending(&mut self, output_name: &str) {
        for entry in &mut self.entries {
            if entry.key.output_name == output_name {
                entry.pending = None;
            }
        }
    }

    /// retires what this output stopped preparing
    pub(super) fn finish_frame(
        &mut self,
        snapshots: &mut AnimationSnapshotCache,
        output_name: &str,
    ) {
        let before = self.transitions();
        let live = &self.live;
        self.entries
            .retain(|entry| entry.key.output_name != output_name || live.contains(&entry.key));
        // whatever produced no entry still has to give its latch back; see
        // `attempted`.
        self.attempted
            .retain(|key| key.output_name != output_name || live.contains(key));
        let after = self.transitions();
        for (view_id, generation) in before.difference(&after) {
            snapshots.release_transition(*view_id, *generation);
        }
        snapshots.maintain();
    }

    /// every transition this cache is still preparing, on any output
    fn transitions(&self) -> HashSet<(ViewId, TransitionGeneration)> {
        self.attempted
            .iter()
            .map(|key| (key.view_id, key.generation))
            .collect()
    }

    pub(super) fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    pub(super) const fn has_failed(&self) -> bool {
        self.failed
    }
}

/// what one output's attempt to draw a resize produced
pub(super) enum TransitionRenderOutcome {
    Element(Box<SceneRenderElement>),
    /// nothing of this transition is drawn on this output. Not a failure
    Absent,
    /// this output should present the ready target instead
    Failed,
}

impl TransitionRenderOutcome {
    fn from_accepted(accepted: Option<SceneRenderElement>) -> Self {
        accepted.map_or(Self::Absent, |element| Self::Element(Box::new(element)))
    }

    pub(super) fn element(self) -> Option<SceneRenderElement> {
        match self {
            Self::Element(element) => Some(*element),
            Self::Absent | Self::Failed => None,
        }
    }

    pub(super) const fn is_absent(&self) -> bool {
        matches!(self, Self::Absent)
    }
}

/// true when `key` is the same transition on a different output
fn is_sibling_source(
    key: &ResizeEntryKey,
    view_id: ViewId,
    generation: TransitionGeneration,
    output_name: &str,
) -> bool {
    key.view_id == view_id && key.generation == generation && key.output_name != output_name
}

fn entry_key(resize: &SceneResize, output: SceneOutput<'_>) -> ResizeEntryKey {
    ResizeEntryKey {
        view_id: resize.view_id,
        generation: resize.generation,
        output_name: output.name.to_owned(),
    }
}

fn prepare_destination(
    renderer: &mut GlesRenderer,
    snapshots: &mut AnimationSnapshotCache,
    resize: &SceneResize,
    output: SceneOutput<'_>,
) -> Result<GlesTexture, ResizeRenderError> {
    let mut scene = resize.destination.clone();
    scene.opacity = 1.0;
    scene.rounding = None;
    scene.protocol_blur = None;
    scene.image = SceneViewImage::Unrelated;
    let descriptor = snapshot_descriptor(
        resize,
        AnimationSnapshotRole::Destination,
        resize.target_outer,
        resize.target_content,
        resize.content_revision,
        output,
    );
    snapshots
        .prepare_scene(
            renderer,
            SceneAnimationSnapshotRequest { descriptor, scene },
        )
        .map(|snapshot| snapshot.ordered_texture().clone())
        .map_err(ResizeRenderError::DestinationSnapshot)
}

fn snapshot_descriptor(
    resize: &SceneResize,
    role: AnimationSnapshotRole,
    outer: crate::layout::LayoutRect,
    content: crate::layout::LayoutRect,
    content_revision: u64,
    output: SceneOutput<'_>,
) -> CachedAnimationSnapshotRequest {
    CachedAnimationSnapshotRequest {
        view_id: resize.view_id,
        transition: resize.generation,
        role,
        output_name: output.name.to_owned(),
        outer,
        content,
        content_revision,
        output_geometry: output.geometry,
        output_scale: output.scale,
        output_transform: output.transform,
        visual_epoch: 0,
    }
}

/// copies `frozen` into a `physical_size` texture, repeating its outermost row
/// and column into whatever `frozen` does not cover
fn render_frozen_content(
    renderer: &mut GlesRenderer,
    frozen: &GlesTexture,
    physical_size: Size<i32, smithay::utils::Physical>,
    extension: i32,
) -> Result<(GlesTexture, SyncPoint), ResizeRenderError> {
    use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};

    if physical_size.w <= 0 || physical_size.h <= 0 {
        return Err(ResizeRenderError::InvalidGeometry);
    }
    let frozen_size = frozen.size();
    let allowed = extension
        .max(0)
        .saturating_add(super::animation_snapshot::PHYSICAL_ROUNDING_SLACK);
    let (extend_w, extend_h) = (
        physical_size.w.saturating_sub(frozen_size.w).max(0),
        physical_size.h.saturating_sub(frozen_size.h).max(0),
    );
    if extend_w > allowed || extend_h > allowed {
        return Err(ResizeRenderError::FrozenContentCoverage);
    }
    let buffer = TextureBuffer::from_texture(renderer, frozen.clone(), 1, Transform::Normal, None);
    let copy_size = (
        physical_size.w.min(frozen_size.w),
        physical_size.h.min(frozen_size.h),
    );
    let texture_element =
        |location: (i32, i32), source: Rectangle<f64, Logical>, size: (i32, i32)| {
            TextureRenderElement::from_texture_buffer(
                (f64::from(location.0), f64::from(location.1)),
                &buffer,
                None,
                Some(source),
                Some(size.into()),
                Kind::Unspecified,
            )
        };
    const SLIVER: f64 = 1.0 / 64.0;
    let last = |extent: i32| f64::from(extent - 1) + 0.5 - SLIVER;
    let column = |height: i32| Size::<f64, Logical>::from((SLIVER, f64::from(height)));
    let row = |width: i32| Size::<f64, Logical>::from((f64::from(width), SLIVER));
    let mut elements = vec![texture_element(
        (0, 0),
        Rectangle::from_size(Size::from((f64::from(copy_size.0), f64::from(copy_size.1)))),
        copy_size,
    )];
    if extend_w > 0 {
        elements.push(texture_element(
            (frozen_size.w, 0),
            Rectangle::new((last(frozen_size.w), 0.0).into(), column(copy_size.1)),
            (extend_w, copy_size.1),
        ));
    }
    if extend_h > 0 {
        elements.push(texture_element(
            (0, frozen_size.h),
            Rectangle::new((0.0, last(frozen_size.h)).into(), row(copy_size.0)),
            (copy_size.0, extend_h),
        ));
    }
    if extend_w > 0 && extend_h > 0 {
        elements.push(texture_element(
            (frozen_size.w, frozen_size.h),
            Rectangle::new(
                (last(frozen_size.w), last(frozen_size.h)).into(),
                (SLIVER, SLIVER).into(),
            ),
            (extend_w, extend_h),
        ));
    }
    let buffer_size: Size<i32, Buffer> = (physical_size.w, physical_size.h).into();
    let mut texture =
        Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, buffer_size)
            .snapshot_context("allocating frozen resize texture")
            .map_err(ResizeRenderError::Renderer)?;
    let mut framebuffer = renderer
        .bind(&mut texture)
        .snapshot_context("binding frozen resize texture")
        .map_err(ResizeRenderError::Renderer)?;
    let mut tracker = OutputDamageTracker::new(physical_size, 1.0, Transform::Normal);
    let result = tracker
        .render_output(
            renderer,
            &mut framebuffer,
            0,
            &elements,
            Color32F::TRANSPARENT,
        )
        .snapshot_context("rendering frozen resize texture")
        .map_err(ResizeRenderError::Renderer)?;
    if result.damage.is_none() {
        return Err(ResizeRenderError::Renderer(
            SnapshotRenderError::UndrawnTexture,
        ));
    }
    let sync = result.sync;
    drop(framebuffer);
    Ok((texture, sync))
}

/// the physical rectangle a texture drawn over `content` keeps, or `None` when `clip` removes it
pub(super) fn texture_crop(
    content: Rectangle<i32, Logical>,
    clip: Option<Rectangle<i32, Logical>>,
    output: SceneOutput<'_>,
) -> Option<Rectangle<i32, smithay::utils::Physical>> {
    let physical = physical_rect_from_rounded_edges(content, output.geometry, output.scale);
    let Some(clip) = clip else {
        return Some(physical);
    };
    physical
        .intersection(physical_rect_from_rounded_edges(
            clip,
            output.geometry,
            output.scale,
        ))
        .filter(|crop| !crop.is_empty())
}

/// whether `clip` leaves nothing of a texture drawn over `content`, which is not a failure
pub(super) fn texture_clipped_away(
    content: Rectangle<i32, Logical>,
    clip: Option<Rectangle<i32, Logical>>,
    output: SceneOutput<'_>,
) -> bool {
    texture_crop(content, clip, output).is_none()
}

pub(super) fn resize_texture_element(
    renderer: &mut GlesRenderer,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    opacity: f32,
    radius: sweets_config::CornerRadius,
    output: SceneOutput<'_>,
    clip: Option<Rectangle<i32, Logical>>,
) -> Option<SceneRenderElement> {
    use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};

    let physical = physical_rect_from_rounded_edges(content, output.geometry, output.scale);
    let crop = texture_crop(content, clip, output)?;
    let local_shape = Rectangle::new(
        (content.loc - output.geometry.loc).to_f64(),
        content.size.to_f64(),
    );
    let texture_size = texture.size();
    let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
    let element = TextureRenderElement::from_texture_buffer(
        local_shape.loc.to_physical(output.scale),
        &buffer,
        Some(opacity.clamp(0.0, 1.0)),
        Some(Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        )))),
        Some(content.size),
        Kind::Unspecified,
    );
    if radius.is_zero() {
        return CropRenderElement::from_element(element, output.scale, crop).map(Into::into);
    }
    let (Some(shader), _, _) = shaders(renderer) else {
        return None;
    };
    let mapping = TextureRoundingMapping {
        buffer_size: (texture_size.w, texture_size.h).into(),
        view_src: Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        ))),
        transform: Transform::Normal,
        y_inverted: false,
    };
    let rounded = RoundedTextureRenderElement::from_snapshot(
        element,
        output.scale,
        local_shape,
        fitted_radius(radius, local_shape.size),
        mapping,
        shader,
    );
    if crop == physical {
        return Some(rounded.into());
    }
    CropRenderElement::from_element(rounded, output.scale, crop).map(Into::into)
}

#[derive(Debug)]
enum ResizeRenderError {
    InvalidGeometry,
    FrozenContentCoverage,
    MissingSourceFrame,
    MissingDestinationFrame,
    SourceSnapshot(AnimationSnapshotError),
    DestinationSnapshot(AnimationSnapshotError),
    Shader,
    Renderer(SnapshotRenderError),
}

impl std::fmt::Display for ResizeRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidGeometry => "invalid intermediate geometry",
            Self::FrozenContentCoverage => "frozen content does not cover intermediate geometry",
            Self::MissingSourceFrame => "source frame was not prepared for this path",
            Self::MissingDestinationFrame => {
                "destination frame is required by this path and is not committed yet"
            }
            Self::SourceSnapshot(error) => {
                return write!(formatter, "source snapshot is unavailable: {error}");
            }
            Self::DestinationSnapshot(error) => {
                return write!(formatter, "destination snapshot is unavailable: {error}");
            }
            Self::Shader => "resize shader is unavailable",
            Self::Renderer(error) => {
                return write!(
                    formatter,
                    "renderer could not prepare the resize texture: {error}"
                );
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::renderer::{
            Color32F, ExportMem, Texture,
            element::{Id, Kind, solid::SolidColorRenderElement},
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
        },
        utils::{Physical, Rectangle},
    };

    use super::{ResizeEntryKey, is_sibling_source, render_frozen_content};
    use crate::rendering::animation_snapshot::render_snapshot_elements;

    #[test]
    fn a_sibling_source_frame_is_the_same_transition_on_another_output() {
        let view = crate::desktop::ViewId::for_test(1);
        let generation = crate::animation::TransitionGeneration::FIRST;
        let key = |output: &str, generation| ResizeEntryKey {
            view_id: view,
            generation,
            output_name: output.to_owned(),
        };

        assert!(is_sibling_source(
            &key("DP-1", generation),
            view,
            generation,
            "DP-4"
        ));
        // the asking output's own entry is what the caller already failed to
        // find, so it is never the sibling
        assert!(!is_sibling_source(
            &key("DP-4", generation),
            view,
            generation,
            "DP-4"
        ));
        // two transitions on one view are two different images; borrowing
        // across them would draw the window as it looked a round ago
        assert!(!is_sibling_source(
            &key("DP-1", generation.next()),
            view,
            generation,
            "DP-4"
        ));
        assert!(!is_sibling_source(
            &key("DP-1", generation),
            crate::desktop::ViewId::for_test(2),
            generation,
            "DP-4"
        ));
    }

    #[test]
    fn frozen_content_is_cropped_one_to_one_without_blending_or_stretching() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = crate::rendering::surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; frozen resize lab skipped");
            return;
        };
        let clip = Rectangle::<i32, Physical>::new((0, 0).into(), (4, 2).into());
        let source_elements = [
            SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new((0, 0).into(), (2, 2).into()),
                CommitCounter::default(),
                Color32F::new(1.0, 0.0, 0.0, 1.0),
                Kind::Unspecified,
            ),
            SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new((2, 0).into(), (2, 2).into()),
                CommitCounter::default(),
                Color32F::new(0.0, 1.0, 0.0, 1.0),
                Kind::Unspecified,
            ),
        ];
        let (source, source_sync) =
            render_snapshot_elements(&mut renderer, clip, 1.0, &source_elements)
                .expect("source pattern renders");
        source_sync.wait().expect("source pattern completes");

        let (full, full_sync) = render_frozen_content(&mut renderer, &source, (4, 2).into(), 0)
            .expect("full frozen texture renders");
        full_sync.wait().expect("full frozen texture completes");
        let full = read_texture(&mut renderer, &full);
        assert_eq!(
            full.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [255, 0, 0, 255])
                .count(),
            4
        );
        assert_eq!(
            full.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [0, 255, 0, 255])
                .count(),
            4
        );

        let (cropped, cropped_sync) =
            render_frozen_content(&mut renderer, &source, (2, 2).into(), 0)
                .expect("frozen texture crops");
        cropped_sync.wait().expect("frozen crop completes");
        let cropped = read_texture(&mut renderer, &cropped);
        assert!(
            cropped
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [255, 0, 0, 255])
        );

        let (wide, wide_sync) = render_frozen_content(&mut renderer, &source, (8, 2).into(), 4)
            .expect("a bounded edge repeat fills the slot");
        wide_sync.wait().expect("wide edge repeat completes");
        let wide = read_texture(&mut renderer, &wide);
        assert_eq!(
            wide.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [255, 0, 0, 255])
                .count(),
            4,
            "the image itself is copied 1:1, never resampled"
        );
        assert_eq!(
            wide.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [0, 255, 0, 255])
                .count(),
            12,
            "the outermost column fills the remaining four, without bleeding"
        );
        assert!(
            render_frozen_content(&mut renderer, &source, (8, 2).into(), 1).is_err(),
            "beyond the bound a frame is a partial image, not an unpainted strip"
        );

        let (rounded, rounded_sync) =
            render_frozen_content(&mut renderer, &source, (6, 2).into(), 0)
                .expect("two rounding pixels extend without a bound of their own");
        rounded_sync.wait().expect("rounding extension completes");
        drop(read_texture(&mut renderer, &rounded));
        assert!(
            render_frozen_content(&mut renderer, &source, (7, 2).into(), 0).is_err(),
            "past the rounding slack, with no path bound, the frame is partial"
        );

        let (extended, extended_sync) =
            render_frozen_content(&mut renderer, &source, (5, 2).into(), 0)
                .expect("one fractional-rounding edge pixel extends");
        extended_sync
            .wait()
            .expect("frozen edge extension completes");
        let extended = read_texture(&mut renderer, &extended);
        assert_eq!(
            extended
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [255, 0, 0, 255])
                .count(),
            4
        );
        assert_eq!(
            extended
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [0, 255, 0, 255])
                .count(),
            6
        );
    }

    fn read_texture(renderer: &mut GlesRenderer, texture: &GlesTexture) -> Vec<u8> {
        let mapping = renderer
            .copy_texture(
                texture,
                Rectangle::from_size(texture.size()),
                smithay::backend::allocator::Fourcc::Abgr8888,
            )
            .expect("resize texture can be downloaded");
        renderer
            .map_texture(&mapping)
            .expect("resize texture can be mapped")
            .to_vec()
    }
}
