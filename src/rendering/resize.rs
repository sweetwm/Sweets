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
use tracing::warn;

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    shell::{FrozenResizeContent, SceneResize, SurfaceDamagePolicy},
};

use super::animation_snapshot::AnimationSnapshotError;
use super::{
    SceneOutput, SceneRenderElement,
    animation_snapshot::{
        AnimationSnapshotCache, AnimationSnapshotRole, CachedAnimationSnapshotRequest,
        SceneAnimationSnapshotRequest,
    },
    geometry::physical_rect_from_rounded_edges,
    rounding::{RoundedTextureRenderElement, TextureRoundingMapping, fitted_radius, shaders},
    snapshot::ViewImageCache,
};

struct PendingResizeTexture {
    texture: GlesTexture,
    sync: SyncPoint,
    /// Where this frame is drawn.
    content: Rectangle<i32, Logical>,
    /// What the frame was cropped to, which is the size the texture actually
    /// has. It differs from `content` only under a residual opening transform,
    /// and then the texture maps into `content` as one scaled whole object.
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
    /// True on the output pacing this transition.
    ///
    /// Only that one publishes the view's cached image, so a seam-visible
    /// resize cannot leave a later close holding the neighbour's copy of the
    /// window at the neighbour's density.
    owns_content: bool,
    /// Absent for a transition whose destination frame covers its whole path.
    ///
    /// Such a resize never submits the source frame, so requiring an image of
    /// where the window came from would reject it for no pixel it draws - and
    /// that is exactly the window a pointer release drops, whose last frame
    /// came from the direct-move overlay rather than a slot the renderer
    /// cached.
    source: Option<GlesTexture>,
    accepted: Option<AcceptedResizeTexture>,
    pending: Option<PendingResizeTexture>,
}

/// One transition on one output. A resize that crosses the seam is prepared
/// once per output, because each holds the window's pixels at its own scale.
#[derive(Clone, Eq, Hash, PartialEq)]
struct ResizeEntryKey {
    view_id: ViewId,
    generation: TransitionGeneration,
    output_name: String,
}

#[derive(Default)]
pub(super) struct ResizeRenderCache {
    entries: Vec<ResizeEntry>,
    /// Every transition this cache has asked the snapshot store about.
    ///
    /// A failed snapshot latches its qualification so the renderer does not
    /// retry a failing allocation once per frame, and only `release_transition`
    /// frees that latch. It creates no entry, though, so tracking releases
    /// through `entries` alone leaves a failure latched for the rest of the
    /// session: the bounded table fills with transitions that ended long ago,
    /// and every later animation - in every family, on every output - fails
    /// closed with `EntryLimit`. A transition has to be remembered from the
    /// moment it is attempted, not from the moment it succeeds.
    attempted: HashSet<ResizeEntryKey>,
    live: HashSet<ResizeEntryKey>,
    failed: bool,
}

impl ResizeRenderCache {
    /// Only this output's liveness is forgotten. Another output may be part
    /// way through the same transition, and its entry is not this frame's to
    /// retire.
    pub(super) fn begin_frame(&mut self, output_name: &str) {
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
    ) -> Option<SceneRenderElement> {
        let key = entry_key(resize, output);
        self.live.insert(key.clone());
        if output.target != super::RenderTarget::Display {
            return self.render_accepted(renderer, resize, output);
        }
        self.attempted.insert(key);
        match self.prepare(renderer, snapshots, views, resize, output) {
            Ok(element) => Some(element),
            Err(error) => {
                self.failed = true;
                warn!(
                    view = ?resize.view_id,
                    generation = resize.generation.get(),
                    %error,
                    "window resize animation fell back to the ready presentation"
                );
                None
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
    ) -> Result<SceneRenderElement, ResizeRenderError> {
        if resize.geometry_content.size.0 <= 0 || resize.geometry_content.size.1 <= 0 {
            return Err(ResizeRenderError::InvalidGeometry);
        }
        if !resize.radius.is_zero() && shaders(renderer).0.is_none() {
            return Err(ResizeRenderError::Shader);
        }
        let key = entry_key(resize, output);
        let entry_index = self.entries.iter().position(|entry| entry.key == key);
        let destination = prepare_destination(renderer, snapshots, resize, output)?;
        let index = if let Some(index) = entry_index {
            index
        } else {
            let source = resize
                .samples_source_frame()
                .then(|| self.prepare_source(renderer, snapshots, views, resize, output))
                .transpose()?;
            self.entries.push(ResizeEntry {
                owns_content: key.output_name == resize.destination.output_name,
                key,
                source,
                accepted: None,
                pending: None,
            });
            self.entries.len() - 1
        };

        // The source is the immutable previous frame; the destination is the
        // client's current candidate and must follow covering commits while
        // the transition is live. `prepare_scene` reuses an unchanged content
        // revision, so asking every frame does not rebuild a stable candidate.
        let frozen = match resize.frozen_content {
            FrozenResizeContent::Source => self.entries[index]
                .source
                .as_ref()
                .ok_or(ResizeRenderError::MissingSourceFrame)?,
            FrozenResizeContent::Destination => &destination,
        };
        let content = Rectangle::new(
            resize.geometry_content.location.into(),
            resize.geometry_content.size.into(),
        );
        // The frame is cropped to the slot and then mapped into where the slot
        // is drawn. Those differ only while a residual opening transform is
        // decaying, and then the mapping is a uniform scale of one whole
        // object - never a stretch of client content to a slot it does not fit.
        let crop = Rectangle::new(
            resize.crop_content.location.into(),
            resize.crop_content.size.into(),
        );
        let physical_crop = physical_rect_from_rounded_edges(crop, output.geometry, output.scale);
        let (texture, sync) = render_frozen_content(renderer, frozen, physical_crop.size)?;
        self.entries[index].pending = Some(PendingResizeTexture {
            texture: texture.clone(),
            sync,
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
        )
        .ok_or(ResizeRenderError::Shader)
    }

    /// The image of where this window came from.
    ///
    /// A resize this cache already accepted for the same view at that exact
    /// rectangle is that image; otherwise it is a snapshot of the last frame
    /// the renderer cached for the view.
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
        let elements = views.content_elements(resize.view_id, &output.into());
        let descriptor = snapshot_descriptor(
            resize,
            AnimationSnapshotRole::Source,
            resize.source_outer,
            resize.source_content,
            0,
            output,
        );
        snapshots
            .prepare_cached(renderer, descriptor, elements)
            .map(|snapshot| snapshot.ordered_texture().clone())
            .map_err(ResizeRenderError::SourceSnapshot)
    }

    fn render_accepted(
        &self,
        renderer: &mut GlesRenderer,
        resize: &SceneResize,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let accepted = self
            .entries
            .iter()
            .find(|entry| entry.key == entry_key(resize, output))?
            .accepted
            .as_ref()?;
        resize_texture_element(
            renderer,
            accepted.texture.clone(),
            accepted.content,
            accepted.opacity,
            accepted.radius,
            output,
        )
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
            let _copy_complete = pending.sync.is_reached();
            let replacement = super::snapshot::SnapshotContentReplacement {
                view_id: entry.key.view_id,
                texture: pending.texture.clone(),
                content: pending.content,
                space: pending.space.clone(),
                opacity: pending.opacity,
                radius: pending.radius,
            };
            // A resize draws its border as its own scene element, so the
            // cached one is kept whatever the texture maps into. Only an
            // opening composites its border into the texture, and only that
            // one must drop it.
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
            if entry.owns_content {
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

    /// Retires what this output stopped preparing.
    ///
    /// Only this output's entries are this frame's to retire; a seam-visible
    /// resize is part way through the same transition on the other one. The
    /// snapshot store, though, releases a transition as a whole - its entries
    /// are qualified by output but a release is not - so it is told only once
    /// nothing is preparing that transition on any output.
    pub(super) fn finish_frame(
        &mut self,
        snapshots: &mut AnimationSnapshotCache,
        output_name: &str,
    ) {
        let before = self.transitions();
        let live = &self.live;
        self.entries
            .retain(|entry| entry.key.output_name != output_name || live.contains(&entry.key));
        // Whatever produced no entry still has to give its latch back; see
        // `attempted`.
        self.attempted
            .retain(|key| key.output_name != output_name || live.contains(key));
        let after = self.transitions();
        for (view_id, generation) in before.difference(&after) {
            snapshots.release_transition(*view_id, *generation);
        }
        snapshots.maintain();
    }

    /// Every transition this cache is still preparing, on any output.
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
    scene.snapshot_owner = None;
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
        opacity_basis: 1.0,
        corner_radius: sweets_config::CornerRadius::default(),
        visual_epoch: 0,
        damage_policy: SurfaceDamagePolicy::Tracked,
    }
}

fn render_frozen_content(
    renderer: &mut GlesRenderer,
    frozen: &GlesTexture,
    physical_size: Size<i32, smithay::utils::Physical>,
) -> Result<(GlesTexture, SyncPoint), ResizeRenderError> {
    use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};

    if physical_size.w <= 0 || physical_size.h <= 0 {
        return Err(ResizeRenderError::InvalidGeometry);
    }
    let frozen_size = frozen.size();
    if physical_size.w.saturating_sub(frozen_size.w) > 1
        || physical_size.h.saturating_sub(frozen_size.h) > 1
    {
        return Err(ResizeRenderError::FrozenContentCoverage);
    }
    let buffer = TextureBuffer::from_texture(renderer, frozen.clone(), 1, Transform::Normal, None);
    let copy_size = (
        physical_size.w.min(frozen_size.w),
        physical_size.h.min(frozen_size.h),
    );
    let texture_element = |location: (i32, i32), source: Rectangle<i32, Logical>| {
        TextureRenderElement::from_texture_buffer(
            (f64::from(location.0), f64::from(location.1)),
            &buffer,
            None,
            Some(source.to_f64()),
            Some(source.size),
            Kind::Unspecified,
        )
    };
    let mut elements = vec![texture_element(
        (0, 0),
        Rectangle::from_size(copy_size.into()),
    )];
    if physical_size.w > frozen_size.w {
        elements.push(texture_element(
            (frozen_size.w, 0),
            Rectangle::new((frozen_size.w - 1, 0).into(), (1, copy_size.1).into()),
        ));
    }
    if physical_size.h > frozen_size.h {
        elements.push(texture_element(
            (0, frozen_size.h),
            Rectangle::new((0, frozen_size.h - 1).into(), (copy_size.0, 1).into()),
        ));
    }
    if physical_size.w > frozen_size.w && physical_size.h > frozen_size.h {
        elements.push(texture_element(
            (frozen_size.w, frozen_size.h),
            Rectangle::new((frozen_size.w - 1, frozen_size.h - 1).into(), (1, 1).into()),
        ));
    }
    let buffer_size: Size<i32, Buffer> = (physical_size.w, physical_size.h).into();
    let mut texture =
        Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, buffer_size)
            .map_err(|_| ResizeRenderError::Renderer)?;
    let mut framebuffer = renderer
        .bind(&mut texture)
        .map_err(|_| ResizeRenderError::Renderer)?;
    let mut tracker = OutputDamageTracker::new(physical_size, 1.0, Transform::Normal);
    let result = tracker
        .render_output(
            renderer,
            &mut framebuffer,
            0,
            &elements,
            Color32F::TRANSPARENT,
        )
        .map_err(|_| ResizeRenderError::Renderer)?;
    let sync = result.sync;
    drop(framebuffer);
    Ok((texture, sync))
}

pub(super) fn resize_texture_element(
    renderer: &mut GlesRenderer,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    opacity: f32,
    radius: sweets_config::CornerRadius,
    output: SceneOutput<'_>,
) -> Option<SceneRenderElement> {
    use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};

    let physical = physical_rect_from_rounded_edges(content, output.geometry, output.scale);
    let texture_size = texture.size();
    let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
    let element = TextureRenderElement::from_texture_buffer(
        physical.loc.to_f64(),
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
        return CropRenderElement::from_element(element, output.scale, physical).map(Into::into);
    }
    let (Some(shader), _, _) = shaders(renderer) else {
        return None;
    };
    let local_shape = Rectangle::new(
        (content.loc - output.geometry.loc).to_f64(),
        content.size.to_f64(),
    );
    let mapping = TextureRoundingMapping {
        buffer_size: (texture_size.w, texture_size.h).into(),
        view_src: Rectangle::from_size(Size::<f64, Logical>::from((
            f64::from(texture_size.w),
            f64::from(texture_size.h),
        ))),
        transform: Transform::Normal,
        y_inverted: false,
    };
    Some(
        RoundedTextureRenderElement::from_snapshot(
            element,
            output.scale,
            local_shape,
            fitted_radius(radius, local_shape.size),
            mapping,
            shader,
        )
        .into(),
    )
}

#[derive(Debug)]
enum ResizeRenderError {
    InvalidGeometry,
    FrozenContentCoverage,
    MissingSourceFrame,
    SourceSnapshot(AnimationSnapshotError),
    DestinationSnapshot(AnimationSnapshotError),
    Shader,
    Renderer,
}

impl std::fmt::Display for ResizeRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::InvalidGeometry => "invalid intermediate geometry",
            Self::FrozenContentCoverage => "frozen content does not cover intermediate geometry",
            Self::MissingSourceFrame => "source frame was not prepared for this path",
            Self::SourceSnapshot(error) => {
                return write!(formatter, "source snapshot is unavailable: {error}");
            }
            Self::DestinationSnapshot(error) => {
                return write!(formatter, "destination snapshot is unavailable: {error}");
            }
            Self::Shader => "resize shader is unavailable",
            Self::Renderer => "renderer could not prepare the resize texture",
        })
    }
}

#[cfg(test)]
mod tests {
    use smithay::{
        backend::{
            egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay},
            renderer::{
                Color32F, ExportMem, Texture,
                element::{Id, Kind, solid::SolidColorRenderElement},
                gles::{GlesRenderer, GlesTexture},
                utils::CommitCounter,
            },
        },
        utils::{Physical, Rectangle},
    };

    use super::render_frozen_content;
    use crate::rendering::animation_snapshot::render_snapshot_elements;

    #[test]
    fn frozen_content_is_cropped_one_to_one_without_blending_or_stretching() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = surfaceless_renderer() else {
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

        let (full, full_sync) = render_frozen_content(&mut renderer, &source, (4, 2).into())
            .expect("full frozen texture renders");
        full_sync.wait().expect("full frozen texture completes");
        let full = read_texture(&mut renderer, &full);
        assert_eq!(
            full.chunks_exact(4)
                .filter(|pixel| *pixel == [255, 0, 0, 255])
                .count(),
            4
        );
        assert_eq!(
            full.chunks_exact(4)
                .filter(|pixel| *pixel == [0, 255, 0, 255])
                .count(),
            4
        );

        let (cropped, cropped_sync) = render_frozen_content(&mut renderer, &source, (2, 2).into())
            .expect("frozen texture crops");
        cropped_sync.wait().expect("frozen crop completes");
        let cropped = read_texture(&mut renderer, &cropped);
        assert!(
            cropped
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );

        let (extended, extended_sync) =
            render_frozen_content(&mut renderer, &source, (5, 2).into())
                .expect("one fractional-rounding edge pixel extends");
        extended_sync
            .wait()
            .expect("frozen edge extension completes");
        let extended = read_texture(&mut renderer, &extended);
        assert_eq!(
            extended
                .chunks_exact(4)
                .filter(|pixel| *pixel == [255, 0, 0, 255])
                .count(),
            4
        );
        assert_eq!(
            extended
                .chunks_exact(4)
                .filter(|pixel| *pixel == [0, 255, 0, 255])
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

    #[allow(
        unsafe_code,
        reason = "Smithay EGL construction requires an audited unsafe call"
    )]
    fn surfaceless_renderer() -> Option<GlesRenderer> {
        unsafe {
            let display = EGLDisplay::new(EGLSurfacelessDisplay).ok()?;
            let context = EGLContext::new(&display).ok()?;
            GlesRenderer::new(context).ok()
        }
    }
}
