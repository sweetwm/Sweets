#![allow(
    dead_code,
    reason = "Phase 9 Slice 2 keeps animation snapshots dormant until a later visible transition"
)]

use std::{error::Error, fmt};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Color32F, ErasedContextId, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::{
                Element, RenderElement,
                surface::WaylandSurfaceRenderElement,
                utils::{CropRenderElement, Relocate, RelocateRenderElement},
            },
            gles::{GlesRenderer, GlesTexture},
            sync::SyncPoint,
            utils::Buffer as RendererBuffer,
        },
    },
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    layout::LayoutRect,
    shell::{SceneSurface, SurfaceDamagePolicy, WindowVisualFrame},
};

use super::{
    SceneRenderElement, geometry::physical_rect_from_rounded_edges, snapshot::CachedContentImage,
    surface_tree,
};

const MAX_SNAPSHOT_ENTRIES: usize = 64;
const MAX_SNAPSHOT_DIMENSION: i32 = 16_384;
const MAX_SNAPSHOT_PIXELS: u64 = 67_108_864;
const MAX_TOTAL_SNAPSHOT_PIXELS: u64 = 134_217_728;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct AnimationSnapshotStats {
    pub(crate) created: u64,
    pub(crate) reused: u64,
    pub(crate) released: u64,
    pub(crate) failures: u64,
    pub(crate) live_entries: usize,
    pub(crate) live_pixels: u64,
    pub(crate) max_live_entries: usize,
    pub(crate) max_live_pixels: u64,
    pub(crate) failure_latches: usize,
    pub(crate) failure_overflow_latched: bool,
    pub(crate) close_created: u64,
    pub(crate) close_reused: u64,
    pub(crate) close_released: u64,
    pub(crate) live_close_entries: usize,
    pub(crate) max_live_close_entries: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AnimationSnapshotRole {
    Source,
    Destination,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SnapshotQualification {
    view_id: ViewId,
    transition: TransitionGeneration,
    role: AnimationSnapshotRole,
    output_name: String,
    renderer_context: ErasedContextId,
    scale_bits: u64,
    transform: Transform,
    outer: Rectangle<i32, Logical>,
    content: Rectangle<i32, Logical>,
    surface_location: Point<i32, Logical>,
    visual_epoch: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SnapshotKey {
    qualification: SnapshotQualification,
    content_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DestinationCommitPolicy {
    ReuseExact,
    RetainCovering,
    Replace,
    Reject,
}

fn destination_commit_policy(
    covering_revision: Option<u64>,
    incoming_revision: u64,
    incoming_covers: bool,
) -> DestinationCommitPolicy {
    if covering_revision == Some(incoming_revision) {
        DestinationCommitPolicy::ReuseExact
    } else if incoming_covers {
        DestinationCommitPolicy::Replace
    } else if covering_revision.is_some() {
        DestinationCommitPolicy::RetainCovering
    } else {
        DestinationCommitPolicy::Reject
    }
}

pub(crate) struct AnimationSnapshotRequest<'a> {
    pub(crate) frame: WindowVisualFrame<'a>,
    pub(crate) transition: TransitionGeneration,
    pub(crate) role: AnimationSnapshotRole,
    /// Revision supplied by the future transition owner. It changes for a
    /// destination content update but is deliberately excluded from the
    /// failure latch qualification
    pub(crate) content_revision: u64,
    pub(crate) output_geometry: Rectangle<i32, Logical>,
    pub(crate) output_scale: f64,
    pub(crate) output_transform: Transform,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimationSnapshotMetadata {
    pub(crate) view_id: ViewId,
    pub(crate) transition: TransitionGeneration,
    pub(crate) role: AnimationSnapshotRole,
    pub(crate) output_name: String,
    pub(crate) renderer_context: ErasedContextId,
    pub(crate) outer: Rectangle<i32, Logical>,
    pub(crate) content: Rectangle<i32, Logical>,
    pub(crate) surface_location: Point<i32, Logical>,
    pub(crate) physical_clip: Rectangle<i32, Physical>,
    pub(crate) output_scale: f64,
    pub(crate) output_transform: Transform,
    pub(crate) opacity_basis: f32,
    pub(crate) corner_radius: sweets_config::CornerRadius,
    pub(crate) visual_epoch: u64,
    pub(crate) damage_policy: SurfaceDamagePolicy,
}

enum SnapshotSourceLease {
    Surface {
        elements: Vec<CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
        buffers: Vec<RendererBuffer>,
    },
    Cached(Vec<SceneRenderElement>),
}

struct SnapshotCopyCompletion<L> {
    sync: SyncPoint,
    source_lease: Option<L>,
}

impl<L> SnapshotCopyCompletion<L> {
    fn new(sync: SyncPoint, source_lease: L) -> Self {
        Self {
            sync,
            source_lease: Some(source_lease),
        }
    }

    fn is_ready(&self) -> bool {
        self.sync.is_reached()
    }

    /// Releases imported textures and Smithay renderer-buffer leases only
    /// after the offscreen copy fence has completed. Retaining RendererBuffer
    /// also retains its explicit-sync release point
    fn poll_ready(&mut self) -> bool {
        if !self.is_ready() {
            return false;
        }
        self.source_lease.take();
        true
    }
}

pub(crate) struct PreparedAnimationSnapshot {
    texture: GlesTexture,
    metadata: AnimationSnapshotMetadata,
    completion: SnapshotCopyCompletion<SnapshotSourceLease>,
}

impl PreparedAnimationSnapshot {
    pub(crate) fn texture(&self) -> Option<&GlesTexture> {
        self.completion.is_ready().then_some(&self.texture)
    }

    /// The copy and its consumer are submitted on the same renderer context,
    /// so GL command ordering makes the texture usable before a CPU-side fence
    /// poll reports completion. The retained lease still lives until the fence.
    pub(crate) const fn ordered_texture(&self) -> &GlesTexture {
        &self.texture
    }

    pub(crate) fn metadata(&self) -> &AnimationSnapshotMetadata {
        &self.metadata
    }

    pub(crate) fn poll_ready(&mut self) -> bool {
        self.completion.poll_ready()
    }

    pub(crate) fn retained_source_buffers(&self) -> usize {
        self.completion
            .source_lease
            .as_ref()
            .map_or(0, |lease| match lease {
                SnapshotSourceLease::Surface { buffers, .. } => buffers.len(),
                SnapshotSourceLease::Cached(_) => 0,
            })
    }
}

pub(crate) struct CachedAnimationSnapshotRequest {
    pub(crate) view_id: ViewId,
    pub(crate) transition: TransitionGeneration,
    pub(crate) role: AnimationSnapshotRole,
    pub(crate) output_name: String,
    pub(crate) outer: LayoutRect,
    pub(crate) content: LayoutRect,
    pub(crate) content_revision: u64,
    pub(crate) output_geometry: Rectangle<i32, Logical>,
    pub(crate) output_scale: f64,
    pub(crate) output_transform: Transform,
    pub(crate) opacity_basis: f32,
    pub(crate) corner_radius: sweets_config::CornerRadius,
    pub(crate) visual_epoch: u64,
    pub(crate) damage_policy: SurfaceDamagePolicy,
}

pub(crate) struct SceneAnimationSnapshotRequest {
    pub(crate) descriptor: CachedAnimationSnapshotRequest,
    pub(crate) scene: SceneSurface,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SnapshotFailureReason {
    EmptyContent,
    InvalidGeometry,
    EntryLimit,
    PixelLimit,
    Renderer,
}

#[derive(Debug)]
enum SnapshotPrepareError<E> {
    Rejected(SnapshotFailureReason),
    Latched(SnapshotFailureReason),
    Build(E),
}

struct SnapshotEntry<T> {
    key: SnapshotKey,
    pixels: u64,
    active: bool,
    value: T,
}

struct SnapshotStore<T> {
    entries: Vec<SnapshotEntry<T>>,
    failures: Vec<(SnapshotQualification, SnapshotFailureReason)>,
    total_pixels: u64,
    failure_overflow_latched: bool,
    stats: AnimationSnapshotStats,
}

impl<T> Default for SnapshotStore<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            failures: Vec::new(),
            total_pixels: 0,
            failure_overflow_latched: false,
            stats: AnimationSnapshotStats::default(),
        }
    }
}

impl<T> SnapshotStore<T> {
    fn prepare_with<E>(
        &mut self,
        key: SnapshotKey,
        extent: Size<i32, Physical>,
        build: impl FnOnce() -> Result<T, E>,
    ) -> Result<&mut T, SnapshotPrepareError<E>> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.active && entry.key.qualification == key.qualification)
        {
            self.stats.reused = self.stats.reused.saturating_add(1);
            return Ok(&mut self.entries[index].value);
        }
        if let Some((_, reason)) = self
            .failures
            .iter()
            .find(|(failed, _)| *failed == key.qualification)
        {
            return Err(SnapshotPrepareError::Latched(*reason));
        }
        // Once every bounded qualification slot is occupied, rejecting unseen
        // qualifications is safer than retrying their renderer/allocation
        // failure every frame. Releasing any transition below clears this
        // aggregate latch and permits a later transition to try once.
        if self.failure_overflow_latched {
            return Err(SnapshotPrepareError::Latched(
                SnapshotFailureReason::EntryLimit,
            ));
        }
        let pixels = match snapshot_pixels(extent) {
            Ok(pixels) => pixels,
            Err(reason) => {
                self.latch_failure(key.qualification, reason);
                return Err(SnapshotPrepareError::Rejected(reason));
            }
        };
        let next_pixels = self.total_pixels.saturating_add(pixels);
        if next_pixels > MAX_TOTAL_SNAPSHOT_PIXELS {
            self.latch_failure(key.qualification, SnapshotFailureReason::PixelLimit);
            return Err(SnapshotPrepareError::Rejected(
                SnapshotFailureReason::PixelLimit,
            ));
        }
        if self.entries.len() >= MAX_SNAPSHOT_ENTRIES {
            self.latch_failure(key.qualification, SnapshotFailureReason::EntryLimit);
            return Err(SnapshotPrepareError::Rejected(
                SnapshotFailureReason::EntryLimit,
            ));
        }

        let value = match build() {
            Ok(value) => value,
            Err(error) => {
                self.latch_failure(key.qualification, SnapshotFailureReason::Renderer);
                return Err(SnapshotPrepareError::Build(error));
            }
        };
        self.total_pixels = self.total_pixels.saturating_add(pixels);
        self.entries.push(SnapshotEntry {
            key,
            pixels,
            active: true,
            value,
        });
        self.stats.created = self.stats.created.saturating_add(1);
        self.refresh_live_stats();
        Ok(&mut self
            .entries
            .last_mut()
            .unwrap_or_else(|| unreachable!("the entry was pushed immediately above"))
            .value)
    }

    fn latch_failure(
        &mut self,
        qualification: SnapshotQualification,
        reason: SnapshotFailureReason,
    ) {
        self.stats.failures = self.stats.failures.saturating_add(1);
        if self.failures.len() >= MAX_SNAPSHOT_ENTRIES {
            self.failure_overflow_latched = true;
            self.refresh_live_stats();
            return;
        }
        self.failures.push((qualification, reason));
        self.refresh_live_stats();
    }

    /// Frees one transition's failure latches, and with them the aggregate
    /// overflow latch once the table has room again.
    ///
    /// This lives beside `latch_failure` deliberately: a latch that is taken
    /// here and given back somewhere else is how the table came to fill with
    /// transitions that had already ended.
    fn release_failures(&mut self, view_id: ViewId, transition: TransitionGeneration) {
        self.failures.retain(|(qualification, _)| {
            qualification.view_id != view_id || qualification.transition != transition
        });
        if self.failures.len() < MAX_SNAPSHOT_ENTRIES {
            self.failure_overflow_latched = false;
        }
        self.refresh_live_stats();
    }

    fn record_reuse(&mut self) {
        self.stats.reused = self.stats.reused.saturating_add(1);
    }

    fn refresh_live_stats(&mut self) {
        self.stats.live_entries = self.entries.len();
        self.stats.live_pixels = self.total_pixels;
        self.stats.max_live_entries = self.stats.max_live_entries.max(self.entries.len());
        self.stats.max_live_pixels = self.stats.max_live_pixels.max(self.total_pixels);
        self.stats.failure_latches = self.failures.len();
        self.stats.failure_overflow_latched = self.failure_overflow_latched;
    }

    fn stats(&self) -> AnimationSnapshotStats {
        self.stats
    }
}

fn snapshot_pixels(extent: Size<i32, Physical>) -> Result<u64, SnapshotFailureReason> {
    if extent.w <= 0
        || extent.h <= 0
        || extent.w > MAX_SNAPSHOT_DIMENSION
        || extent.h > MAX_SNAPSHOT_DIMENSION
    {
        return Err(SnapshotFailureReason::InvalidGeometry);
    }
    let pixels = u64::try_from(extent.w)
        .ok()
        .and_then(|width| {
            u64::try_from(extent.h)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(SnapshotFailureReason::PixelLimit)?;
    (pixels <= MAX_SNAPSHOT_PIXELS)
        .then_some(pixels)
        .ok_or(SnapshotFailureReason::PixelLimit)
}

#[derive(Default)]
pub(crate) struct AnimationSnapshotCache {
    snapshots: SnapshotStore<PreparedAnimationSnapshot>,
}

impl AnimationSnapshotCache {
    pub(crate) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        request: AnimationSnapshotRequest<'_>,
    ) -> Result<&mut PreparedAnimationSnapshot, AnimationSnapshotError> {
        self.maintain();
        if !request.output_scale.is_finite() || request.output_scale <= 0.0 {
            return Err(AnimationSnapshotError::Rejected(
                SnapshotFailureReason::InvalidGeometry,
            ));
        }
        let geometry = request.frame.geometry();
        let renderer_context = renderer.context_id().erased();
        let qualification = SnapshotQualification {
            view_id: request.frame.view_id(),
            transition: request.transition,
            role: request.role,
            output_name: request.frame.output_name().to_owned(),
            renderer_context: renderer_context.clone(),
            scale_bits: request.output_scale.to_bits(),
            transform: request.output_transform,
            outer: geometry.outer_rectangle(),
            content: geometry.content_rectangle(),
            surface_location: geometry.surface_location(),
            visual_epoch: request.frame.visual_epoch(),
        };
        let key = SnapshotKey {
            qualification,
            content_revision: request.content_revision,
        };
        let physical_clip = physical_rect_from_rounded_edges(
            geometry.content_rectangle(),
            request.output_geometry,
            request.output_scale,
        );
        let metadata = AnimationSnapshotMetadata {
            view_id: request.frame.view_id(),
            transition: request.transition,
            role: request.role,
            output_name: request.frame.output_name().to_owned(),
            renderer_context,
            outer: geometry.outer_rectangle(),
            content: geometry.content_rectangle(),
            surface_location: geometry.surface_location(),
            physical_clip,
            output_scale: request.output_scale,
            output_transform: request.output_transform,
            opacity_basis: request.frame.opacity(),
            corner_radius: request.frame.corner_radius(),
            visual_epoch: request.frame.visual_epoch(),
            damage_policy: request.frame.damage_policy(),
        };
        self.retire_replaced_destination(&key);
        self.snapshots
            .prepare_with(key, physical_clip.size, || {
                prepare_surface_snapshot(renderer, request, metadata)
            })
            .map_err(AnimationSnapshotError::from_prepare)
    }

    pub(crate) fn prepare_cached(
        &mut self,
        renderer: &mut GlesRenderer,
        request: CachedAnimationSnapshotRequest,
        image: CachedContentImage,
    ) -> Result<&mut PreparedAnimationSnapshot, AnimationSnapshotError> {
        let CachedContentImage {
            elements,
            content: cached_content,
        } = image;
        self.maintain();
        if !request.output_scale.is_finite() || request.output_scale <= 0.0 {
            return Err(AnimationSnapshotError::Rejected(
                SnapshotFailureReason::InvalidGeometry,
            ));
        }
        let renderer_context = renderer.context_id().erased();
        let outer = Rectangle::new(request.outer.location.into(), request.outer.size.into());
        let content = Rectangle::new(request.content.location.into(), request.content.size.into());
        let physical_clip = physical_rect_from_rounded_edges(
            content,
            request.output_geometry,
            request.output_scale,
        );
        let qualification = SnapshotQualification {
            view_id: request.view_id,
            transition: request.transition,
            role: request.role,
            output_name: request.output_name.clone(),
            renderer_context: renderer_context.clone(),
            scale_bits: request.output_scale.to_bits(),
            transform: request.output_transform,
            outer,
            content,
            surface_location: request.content.location.into(),
            visual_epoch: request.visual_epoch,
        };
        let key = SnapshotKey {
            qualification,
            content_revision: request.content_revision,
        };
        let metadata = AnimationSnapshotMetadata {
            view_id: request.view_id,
            transition: request.transition,
            role: request.role,
            output_name: request.output_name,
            renderer_context,
            outer,
            content,
            surface_location: request.content.location.into(),
            physical_clip,
            output_scale: request.output_scale,
            output_transform: request.output_transform,
            opacity_basis: request.opacity_basis,
            corner_radius: request.corner_radius,
            visual_epoch: request.visual_epoch,
            damage_policy: request.damage_policy,
        };
        self.retire_replaced_destination(&key);
        self.snapshots
            .prepare_with(key, physical_clip.size, || {
                if elements.is_empty() {
                    return Err(SnapshotRenderError::EmptyContent);
                }
                let Some(cached_clip) = cached_source_clip(
                    elements
                        .iter()
                        .map(|element| element.geometry(Scale::from(request.output_scale))),
                    cached_content,
                    physical_clip,
                ) else {
                    // Short by more than rounding, so the image genuinely does
                    // not cover the source. The shortfall, not just the fact of
                    // it: this sends the transition to the destination-frame
                    // fallback, which repeats an edge over the whole distance
                    // between the two ends, so how far the image falls short is
                    // what separates a shortfall worth absorbing from a visible
                    // smear. Without these numbers the only way to tell them
                    // apart is another instrumented build.
                    tracing::debug!(
                        view = ?request.view_id,
                        role = ?request.role,
                        nodes = elements.len(),
                        cached_extent = ?merged_extent(
                            elements
                                .iter()
                                .map(|element| element.geometry(Scale::from(request.output_scale))),
                        ),
                        ?cached_content,
                        requested = ?physical_clip,
                        "cached view image does not cover the requested snapshot source"
                    );
                    return Err(SnapshotRenderError::IncompleteContent);
                };
                let (texture, sync) = render_snapshot_elements(
                    renderer,
                    cached_clip,
                    request.output_scale,
                    &elements,
                )?;
                Ok(PreparedAnimationSnapshot {
                    texture,
                    metadata,
                    completion: SnapshotCopyCompletion::new(
                        sync,
                        SnapshotSourceLease::Cached(elements),
                    ),
                })
            })
            .map_err(AnimationSnapshotError::from_prepare)
    }

    pub(crate) fn prepare_scene(
        &mut self,
        renderer: &mut GlesRenderer,
        request: SceneAnimationSnapshotRequest,
    ) -> Result<&mut PreparedAnimationSnapshot, AnimationSnapshotError> {
        self.maintain();
        let descriptor = request.descriptor;
        if !descriptor.output_scale.is_finite() || descriptor.output_scale <= 0.0 {
            return Err(AnimationSnapshotError::Rejected(
                SnapshotFailureReason::InvalidGeometry,
            ));
        }
        let renderer_context = renderer.context_id().erased();
        let outer = Rectangle::new(
            descriptor.outer.location.into(),
            descriptor.outer.size.into(),
        );
        let content = Rectangle::new(
            descriptor.content.location.into(),
            descriptor.content.size.into(),
        );
        let physical_clip = physical_rect_from_rounded_edges(
            content,
            descriptor.output_geometry,
            descriptor.output_scale,
        );
        let qualification = SnapshotQualification {
            view_id: descriptor.view_id,
            transition: descriptor.transition,
            role: descriptor.role,
            output_name: descriptor.output_name.clone(),
            renderer_context: renderer_context.clone(),
            scale_bits: descriptor.output_scale.to_bits(),
            transform: descriptor.output_transform,
            outer,
            content,
            surface_location: request.scene.location,
            visual_epoch: descriptor.visual_epoch,
        };
        let key = SnapshotKey {
            qualification,
            content_revision: descriptor.content_revision,
        };
        let metadata = AnimationSnapshotMetadata {
            view_id: descriptor.view_id,
            transition: descriptor.transition,
            role: descriptor.role,
            output_name: descriptor.output_name,
            renderer_context,
            outer,
            content,
            surface_location: request.scene.location,
            physical_clip,
            output_scale: descriptor.output_scale,
            output_transform: descriptor.output_transform,
            opacity_basis: descriptor.opacity_basis,
            corner_radius: descriptor.corner_radius,
            visual_epoch: descriptor.visual_epoch,
            damage_policy: descriptor.damage_policy,
        };
        let existing = self
            .snapshots
            .entries
            .iter()
            .position(|entry| entry.active && entry.key.qualification == key.qualification);
        let existing_revision =
            existing.map(|index| self.snapshots.entries[index].key.content_revision);
        if destination_commit_policy(existing_revision, key.content_revision, false)
            == DestinationCommitPolicy::ReuseExact
        {
            let index =
                existing.unwrap_or_else(|| unreachable!("ReuseExact requires a covering revision"));
            self.snapshots.record_reuse();
            return Ok(&mut self.snapshots.entries[index].value);
        }
        let tree = surface_tree::snapshot(
            renderer,
            &request.scene,
            descriptor.output_geometry,
            descriptor.output_scale,
        );
        // The snapshot copies every renderable node cropped to this clip, and
        // the committed XDG window geometry the configure fence already
        // accepted is bounded by the same tree. A client may compose its
        // accepted rectangle from ordinary descendants — Chromium keeps a small
        // root and presents its window from a subsurface — so admitting only
        // the root node would reject a complete committed window that the
        // snapshot can render in full.
        let committed_extent = committed_tree_extent(&tree, descriptor.output_scale);
        let incoming_covers =
            committed_extent.is_some_and(|extent| extent.contains_rect(physical_clip));
        match destination_commit_policy(existing_revision, key.content_revision, incoming_covers) {
            DestinationCommitPolicy::RetainCovering => {
                let index = existing
                    .unwrap_or_else(|| unreachable!("RetainCovering requires a covering revision"));
                self.snapshots.record_reuse();
                tracing::debug!(
                    scene_location = ?request.scene.location,
                    clip = ?physical_clip,
                    ?committed_extent,
                    "retaining the last covering resize destination after a non-covering commit"
                );
                return Ok(&mut self.snapshots.entries[index].value);
            }
            DestinationCommitPolicy::Reject => {
                // Keep the exact geometry that failed: a future discrepancy is
                // otherwise indistinguishable between a stale client revision
                // and a coverage rule that disagrees with the configure fence.
                tracing::debug!(
                    view = ?descriptor.view_id,
                    role = ?descriptor.role,
                    nodes = tree.nodes.len(),
                    scene_location = ?request.scene.location,
                    clip = ?physical_clip,
                    ?committed_extent,
                    "managed content does not cover the requested animation snapshot"
                );
                return Err(AnimationSnapshotError::Render(
                    SnapshotRenderError::IncompleteContent,
                ));
            }
            DestinationCommitPolicy::Replace => {}
            DestinationCommitPolicy::ReuseExact => unreachable!("ReuseExact returned above"),
        }
        self.retire_replaced_destination(&key);
        self.snapshots
            .prepare_with(key, physical_clip.size, || {
                prepare_scene_surface_snapshot(renderer, tree, descriptor.output_scale, metadata)
            })
            .map_err(AnimationSnapshotError::from_prepare)
    }

    fn retire_replaced_destination(&mut self, key: &SnapshotKey) {
        if key.qualification.role != AnimationSnapshotRole::Destination {
            return;
        }
        for entry in &mut self.snapshots.entries {
            if entry.active
                && entry.key.qualification == key.qualification
                && entry.key.content_revision != key.content_revision
            {
                entry.active = false;
            }
        }
        self.maintain();
    }

    /// Ends one transition's ownership without releasing imported client
    /// buffers before an outstanding GPU copy has completed
    pub(crate) fn release_transition(&mut self, view_id: ViewId, transition: TransitionGeneration) {
        for entry in &mut self.snapshots.entries {
            if entry.key.qualification.view_id == view_id
                && entry.key.qualification.transition == transition
            {
                entry.active = false;
            }
        }
        self.snapshots.release_failures(view_id, transition);
        self.maintain();
    }

    /// Polls fences only; it never waits on the compositor event loop
    pub(crate) fn maintain(&mut self) {
        let before = self.snapshots.entries.len();
        let mut retained_pixels = 0;
        self.snapshots.entries.retain_mut(|entry| {
            let copy_complete = entry.value.poll_ready();
            let retain = entry.active || !copy_complete;
            if retain {
                retained_pixels += entry.pixels;
            }
            retain
        });
        self.snapshots.total_pixels = retained_pixels;
        let released = before.saturating_sub(self.snapshots.entries.len());
        self.snapshots.stats.released = self
            .snapshots
            .stats
            .released
            .saturating_add(released as u64);
        self.snapshots.refresh_live_stats();
    }

    pub(crate) fn stats(&self) -> AnimationSnapshotStats {
        self.snapshots.stats()
    }
}

fn prepare_surface_snapshot(
    renderer: &mut GlesRenderer,
    request: AnimationSnapshotRequest<'_>,
    metadata: AnimationSnapshotMetadata,
) -> Result<PreparedAnimationSnapshot, SnapshotRenderError> {
    let scene = request.frame.snapshot_scene_surface();
    let tree = surface_tree::snapshot(
        renderer,
        &scene,
        request.output_geometry,
        request.output_scale,
    );
    let elements = tree
        .nodes
        .into_iter()
        .filter_map(|node| {
            CropRenderElement::from_element(
                node.surface,
                request.output_scale,
                metadata.physical_clip,
            )
        })
        .collect::<Vec<_>>();
    if elements.is_empty() {
        return Err(SnapshotRenderError::EmptyContent);
    }
    let source_lease = SnapshotSourceLease::Surface {
        elements,
        buffers: tree.buffers,
    };
    let (texture, sync) = render_snapshot_elements(
        renderer,
        metadata.physical_clip,
        request.output_scale,
        match &source_lease {
            SnapshotSourceLease::Surface { elements, .. } => elements,
            SnapshotSourceLease::Cached(_) => unreachable!("the lease was built as Surface above"),
        },
    )?;
    Ok(PreparedAnimationSnapshot {
        texture,
        metadata,
        completion: SnapshotCopyCompletion::new(sync, source_lease),
    })
}

fn prepare_scene_surface_snapshot(
    renderer: &mut GlesRenderer,
    tree: surface_tree::SnapshotSurfaceTree,
    output_scale: f64,
    metadata: AnimationSnapshotMetadata,
) -> Result<PreparedAnimationSnapshot, SnapshotRenderError> {
    let elements = tree
        .nodes
        .into_iter()
        .filter_map(|node| {
            CropRenderElement::from_element(node.surface, output_scale, metadata.physical_clip)
        })
        .collect::<Vec<_>>();
    if elements.is_empty() {
        return Err(SnapshotRenderError::EmptyContent);
    }
    let source_lease = SnapshotSourceLease::Surface {
        elements,
        buffers: tree.buffers,
    };
    let (texture, sync) = render_snapshot_elements(
        renderer,
        metadata.physical_clip,
        output_scale,
        match &source_lease {
            SnapshotSourceLease::Surface { elements, .. } => elements,
            SnapshotSourceLease::Cached(_) => unreachable!("the lease was built as Surface above"),
        },
    )?;
    Ok(PreparedAnimationSnapshot {
        texture,
        metadata,
        completion: SnapshotCopyCompletion::new(sync, source_lease),
    })
}

pub(super) fn render_snapshot_elements<E>(
    renderer: &mut GlesRenderer,
    physical_clip: Rectangle<i32, Physical>,
    scale: f64,
    elements: &[E],
) -> Result<(GlesTexture, SyncPoint), SnapshotRenderError>
where
    E: RenderElement<GlesRenderer>,
{
    let buffer_size: Size<i32, Buffer> = (physical_clip.size.w, physical_clip.size.h).into();
    let mut texture =
        Offscreen::<GlesTexture>::create_buffer(renderer, Fourcc::Abgr8888, buffer_size)
            .snapshot_context("allocating animation snapshot texture")?;
    let relocated = elements
        .iter()
        .map(|element| {
            RelocateRenderElement::from_element(
                element,
                physical_clip.loc.upscale(-1),
                Relocate::Relative,
            )
        })
        .collect::<Vec<_>>();
    let mut framebuffer = renderer
        .bind(&mut texture)
        .snapshot_context("binding animation snapshot texture")?;
    let mut tracker = OutputDamageTracker::new(physical_clip.size, scale, Transform::Normal);
    let result = tracker
        .render_output(
            renderer,
            &mut framebuffer,
            0,
            &relocated,
            Color32F::TRANSPARENT,
        )
        .snapshot_context("rendering animation snapshot texture")?;
    let sync = result.sync;
    drop(framebuffer);
    Ok((texture, sync))
}

/// Physical extent of every renderable node in one committed managed surface
/// tree. This is the renderer's view of the same rectangle that
/// `window_geometry` derives from the surface-tree bounding box, so snapshot
/// admission and the configure fence cannot disagree about coverage.
fn committed_tree_extent(
    tree: &surface_tree::SnapshotSurfaceTree,
    output_scale: f64,
) -> Option<Rectangle<i32, Physical>> {
    merged_extent(
        tree.nodes
            .iter()
            .map(|node| node.surface.geometry(Scale::from(output_scale))),
    )
}

fn merged_extent(
    geometries: impl IntoIterator<Item = Rectangle<i32, Physical>>,
) -> Option<Rectangle<i32, Physical>> {
    geometries
        .into_iter()
        .reduce(|extent, geometry| extent.merge(geometry))
}

/// Where to crop a cached frame so the requested source is filled with pixels.
///
/// The requested clip is where the window *is going*; the cached frame is where
/// the window's last drawn frame actually sits, and the two diverge as soon as
/// a transition has moved it. Cropping at the requested origin then samples a
/// shifted region of the frame and leaves the rest transparent - on screen,
/// content offset inside its own border with the background showing through the
/// remainder, in the direction of travel, while the border and backdrop stay
/// correct because they are separate elements.
///
/// The crop is therefore anchored at the window rectangle that frame was drawn
/// for, keeping the requested size, which fills the whole rectangle from real
/// pixels. That anchor is not the elements' extent: a client drawing its own
/// shadow commits a surface tree that hangs outside its window on every side,
/// so the extent's corner is up and to the left of the window by that margin,
/// and cropping there offsets the content down and to the right of its own
/// border by exactly the same amount - the artifact above, with only its sign
/// changed. It reaches every CSD toolkit and no server-side-decorated client,
/// which is why a terminal never showed it.
///
/// The anchored rectangle is kept inside the frame, because pixels are what the
/// caller needs and an anchor recorded on one output can have been narrowed by
/// that output's boundary. A frame smaller than the request cannot fill it
/// however it is placed, so that is rejected rather than padded: a partial
/// source is the same artifact one step later.
/// How far two independently derived physical rectangles may disagree about one
/// logical extent.
///
/// `physical_rect_from_rounded_edges` rounds both endpoints, so a size derived
/// that way sits within a pixel of the exactly scaled extent, and two such
/// derivations - the compositor's requested rectangle and the client frame's
/// own geometry - can differ by two. At a fractional scale that happens
/// constantly: an odd logical origin at scale 1.5 lands both endpoints on a
/// half pixel, so one and the same window is 2118 or 2119 physical pixels tall
/// depending on where it sits.
///
/// This is not a partial image, and the frozen-content path already repeats a
/// frame's outermost row or column over exactly this much. Producer and
/// consumer therefore read one constant: a gate stricter than the budget that
/// exists to absorb it throws away images that would have been used, and the
/// transition falls back to its destination frame - which repeats an edge over
/// the whole distance between the two ends instead of over a pixel. See
/// `render_frozen_content`.
pub(super) const PHYSICAL_ROUNDING_SLACK: i32 = 2;

fn cached_source_clip(
    geometries: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    content: Option<Rectangle<i32, Physical>>,
    requested: Rectangle<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let extent = merged_extent(geometries)?;
    // Never past the image: the crop is rendered into a texture of its own
    // size, so a clip reaching beyond the elements leaves a transparent strip
    // rather than a repeated edge, which is the artifact this gate exists to
    // prevent. Ask for what the frame can actually fill and let the consumer
    // repeat the difference.
    let covered = |extent: i32, requested: i32| {
        (extent >= requested.saturating_sub(PHYSICAL_ROUNDING_SLACK))
            .then_some(extent.min(requested))
    };
    let size = (
        covered(extent.size.w, requested.size.w)?,
        covered(extent.size.h, requested.size.h)?,
    );
    let anchor = content.map_or(extent.loc, |content| content.loc);
    let clamp = |origin: i32, size: i32, low: i32, span: i32| {
        origin.clamp(low, low.saturating_add(span.saturating_sub(size)))
    };
    Some(Rectangle::new(
        (
            clamp(anchor.x, size.0, extent.loc.x, extent.size.w),
            clamp(anchor.y, size.1, extent.loc.y, extent.size.h),
        )
            .into(),
        size.into(),
    ))
}

#[derive(Debug)]
pub(crate) enum AnimationSnapshotError {
    Rejected(SnapshotFailureReason),
    Latched(SnapshotFailureReason),
    Render(SnapshotRenderError),
}

impl AnimationSnapshotError {
    fn from_prepare(error: SnapshotPrepareError<SnapshotRenderError>) -> Self {
        match error {
            SnapshotPrepareError::Rejected(reason) => Self::Rejected(reason),
            SnapshotPrepareError::Latched(reason) => Self::Latched(reason),
            SnapshotPrepareError::Build(error) => Self::Render(error),
        }
    }
}

impl fmt::Display for AnimationSnapshotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(reason) => write!(formatter, "animation snapshot rejected: {reason:?}"),
            Self::Latched(reason) => {
                write!(
                    formatter,
                    "animation snapshot failure remains latched: {reason:?}"
                )
            }
            Self::Render(error) => write!(formatter, "animation snapshot render failed: {error}"),
        }
    }
}

impl Error for AnimationSnapshotError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Render(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum SnapshotRenderError {
    EmptyContent,
    IncompleteContent,
    Renderer {
        operation: &'static str,
        source: Box<dyn Error>,
    },
}

impl fmt::Display for SnapshotRenderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyContent => {
                formatter.write_str("managed surface tree has no renderable content")
            }
            Self::IncompleteContent => formatter
                .write_str("committed managed content does not cover the requested snapshot"),
            Self::Renderer { operation, source } => write!(formatter, "{operation}: {source}"),
        }
    }
}

impl Error for SnapshotRenderError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Renderer { source, .. } => Some(source.as_ref()),
            Self::EmptyContent | Self::IncompleteContent => None,
        }
    }
}

trait SnapshotResultContext<T> {
    fn snapshot_context(self, operation: &'static str) -> Result<T, SnapshotRenderError>;
}

impl<T, E> SnapshotResultContext<T> for Result<T, E>
where
    E: Error + 'static,
{
    fn snapshot_context(self, operation: &'static str) -> Result<T, SnapshotRenderError> {
        self.map_err(|source| SnapshotRenderError::Renderer {
            operation,
            source: Box::new(source),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    use smithay::{
        backend::{
            egl::{EGLContext, EGLDisplay, native::EGLSurfacelessDisplay},
            renderer::{
                Color32F, ContextId, ExportMem, Texture,
                element::{Id, Kind, solid::SolidColorRenderElement},
                gles::{GlesRenderer, GlesTexture},
                sync::{Fence, Interrupted, SyncPoint},
                utils::CommitCounter,
            },
        },
        utils::{Logical, Physical, Rectangle, Size, Transform},
    };

    use super::{
        AnimationSnapshotRole, DestinationCommitPolicy, SnapshotCopyCompletion,
        SnapshotFailureReason, SnapshotKey, SnapshotPrepareError, SnapshotQualification,
        SnapshotStore, cached_source_clip, destination_commit_policy, merged_extent,
        render_snapshot_elements,
    };
    use crate::{animation::TransitionGeneration, desktop::ViewId};

    #[test]
    fn committed_descendants_complete_a_root_that_alone_misses_the_clip() {
        // Chromium keeps a small root surface and presents its window from an
        // ordinary subsurface, so root-only admission rejects a window the
        // configure fence already accepted and the snapshot can draw in full.
        let clip = Rectangle::new((21, 21).into(), (906, 2076).into());
        let root = Rectangle::new((426, 135).into(), (501, 282).into());
        let descendant = Rectangle::new((6, 6).into(), (936, 2106).into());

        assert!(!root.contains_rect(clip));
        let extent = merged_extent([root, descendant]).expect("a non-empty tree has an extent");
        assert!(extent.contains_rect(clip));

        // A tree that genuinely stops short of the clip is still rejected.
        let short = Rectangle::new((21, 21).into(), (906, 1023).into());
        let extent = merged_extent([short]).expect("a non-empty tree has an extent");
        assert!(!extent.contains_rect(clip));
        assert_eq!(merged_extent(std::iter::empty()), None);
    }

    /// A cached frame sits where the window last drew, not where the requested
    /// source says it is going, and the two diverge as soon as a transition has
    /// moved it. Cropping at the requested origin samples a shifted region and
    /// leaves the rest transparent.
    #[test]
    fn a_shifted_cached_frame_is_rebased_to_the_window_it_was_drawn_for() {
        let clip = Rectangle::new((100, 40).into(), (800, 600).into());
        let shifted = Rectangle::new((116, 40).into(), (800, 600).into());

        assert_eq!(
            cached_source_clip([shifted], Some(shifted), clip),
            Some(shifted)
        );
        // With nothing recorded, the frame's own extent is the only anchor
        // available and is what the crop falls back to.
        assert_eq!(cached_source_clip([shifted], None, clip), Some(shifted));
    }

    /// A client that draws its own shadow commits a surface tree larger than
    /// its window on every side, so the extent's corner is outside the window.
    /// Anchoring there offsets the content down and to the right of its own
    /// border by that margin, with the background showing through the rest -
    /// the artifact reported against Nautilus, Chromium and Zen while a
    /// server-side-decorated terminal beside them was correct.
    #[test]
    fn a_client_drawn_shadow_does_not_move_the_crop_off_its_window() {
        // Measured from Nautilus on a headless 2560x1440 output: a 1256x1412
        // window inside a surface tree hanging twenty pixels outside it.
        let window = Rectangle::new((14, 14).into(), (1256, 1412).into());
        let tree = Rectangle::new((-6, -6).into(), (1296, 1452).into());

        assert_eq!(
            cached_source_clip([tree], Some(window), window),
            Some(window)
        );
        // An anchor the frame cannot cover is kept inside it, because pixels
        // are what the caller needs: an anchor recorded on one output can have
        // been narrowed by that output's boundary.
        assert_eq!(
            cached_source_clip(
                [tree],
                Some(Rectangle::new((1200, 14).into(), (1256, 1412).into())),
                window
            ),
            Some(Rectangle::new((34, 14).into(), (1256, 1412).into()))
        );
    }

    /// A frame smaller than the request cannot fill it however it is placed, so
    /// it is rejected rather than padded - a partial source is the same
    /// artifact one step later.
    ///
    /// Rounding is the exception, and it is not a small one: at a fractional
    /// scale the compositor's requested rectangle and the client frame's own
    /// geometry are two independent roundings of one logical extent, so they
    /// disagree by a pixel or two constantly. Rejecting those sent the whole
    /// transition to its destination frame - repeating an edge over the entire
    /// distance between its two ends to save a pixel. A live session showed 26
    /// of 62 rejections at two physical pixels or less, against a long tail of
    /// genuinely partial images that must still be refused.
    #[test]
    fn an_undersized_cached_frame_cannot_fill_the_requested_source() {
        let clip = Rectangle::new((100, 40).into(), (800, 600).into());
        let partial = Rectangle::new((116, 40).into(), (760, 600).into());

        assert_eq!(cached_source_clip([partial], Some(partial), clip), None);
        assert_eq!(cached_source_clip(std::iter::empty(), None, clip), None);
    }

    /// A rounding pixel is absorbed rather than refused, and the clip stays
    /// inside the frame.
    ///
    /// The crop is rendered into a texture of its own size, so a clip reaching
    /// past the elements would leave a transparent strip - the very artifact
    /// the gate above exists to prevent. It therefore asks for what the frame
    /// can fill, and `render_frozen_content` repeats the outermost row or
    /// column over the remainder, which it already does for a mixed-axis path.
    #[test]
    fn a_rounding_pixel_is_absorbed_by_shrinking_the_clip_into_the_frame() {
        let clip = Rectangle::new((100, 40).into(), (800, 600).into());
        // The shape a live session reports: one axis identical, the other a
        // pixel short, because an odd logical origin at scale 1.5 rounds both
        // endpoints outward.
        let rounded = Rectangle::new((116, 40).into(), (800, 599).into());

        assert_eq!(
            cached_source_clip([rounded], Some(rounded), clip),
            Some(Rectangle::new((116, 40).into(), (800, 599).into()))
        );
        // Two pixels is the bound, and the pixel past it is not absorbed.
        let two = Rectangle::new((116, 40).into(), (798, 598).into());
        assert_eq!(
            cached_source_clip([two], Some(two), clip),
            Some(Rectangle::new((116, 40).into(), (798, 598).into()))
        );
        let three = Rectangle::new((116, 40).into(), (797, 600).into());
        assert_eq!(cached_source_clip([three], Some(three), clip), None);
    }

    fn qualification(generation: u64) -> SnapshotQualification {
        SnapshotQualification {
            view_id: ViewId::for_test(7),
            transition: transition_generation(generation),
            role: AnimationSnapshotRole::Destination,
            output_name: "snapshot-test".to_owned(),
            renderer_context: ContextId::<GlesTexture>::new().erased(),
            scale_bits: 1.5f64.to_bits(),
            transform: Transform::Normal,
            outer: Rectangle::<i32, Logical>::new((10, 20).into(), (102, 82).into()),
            content: Rectangle::<i32, Logical>::new((11, 21).into(), (100, 80).into()),
            surface_location: (9, 18).into(),
            visual_epoch: 3,
        }
    }

    fn transition_generation(value: u64) -> TransitionGeneration {
        let mut generation = TransitionGeneration::FIRST;
        for _ in 1..value {
            generation = generation.next();
        }
        generation
    }

    #[test]
    fn late_noncovering_destination_commit_retains_the_last_covering_snapshot() {
        assert_eq!(
            destination_commit_policy(Some(7), 7, false),
            DestinationCommitPolicy::ReuseExact
        );
        assert_eq!(
            destination_commit_policy(Some(7), 8, false),
            DestinationCommitPolicy::RetainCovering
        );
        assert_eq!(
            destination_commit_policy(Some(7), 8, true),
            DestinationCommitPolicy::Replace
        );
        assert_eq!(
            destination_commit_policy(None, 8, false),
            DestinationCommitPolicy::Reject
        );
    }

    #[test]
    fn resource_and_renderer_failures_latch_without_content_commit_retries() {
        let mut store = SnapshotStore::<u8>::default();
        let first_qualification = qualification(1);
        let first = SnapshotKey {
            qualification: first_qualification.clone(),
            content_revision: 1,
        };
        let mut attempts = 0;
        let failure = store.prepare_with(first, Size::from((100, 80)), || {
            attempts += 1;
            Err::<u8, _>("allocation failed")
        });
        assert!(matches!(failure, Err(SnapshotPrepareError::Build(_))));
        assert_eq!(attempts, 1);

        let later_commit = SnapshotKey {
            qualification: first_qualification,
            content_revision: 2,
        };
        let latched = store.prepare_with(later_commit, Size::from((100, 80)), || {
            attempts += 1;
            Ok::<u8, &str>(1)
        });
        assert!(matches!(
            latched,
            Err(SnapshotPrepareError::Latched(
                SnapshotFailureReason::Renderer
            ))
        ));
        assert_eq!(attempts, 1);

        let next_transition = SnapshotKey {
            qualification: qualification(2),
            content_revision: 1,
        };
        assert_eq!(
            *store
                .prepare_with(next_transition, Size::from((100, 80)), || Ok::<u8, &str>(9))
                .expect("a new transition qualification may retry"),
            9
        );
        let invalid = SnapshotKey {
            qualification: qualification(3),
            content_revision: 1,
        };
        assert!(matches!(
            store.prepare_with(invalid, Size::from((0, 80)), || Ok::<u8, &str>(1)),
            Err(SnapshotPrepareError::Rejected(
                SnapshotFailureReason::InvalidGeometry
            ))
        ));
    }

    #[test]
    fn one_transition_qualification_keeps_one_immutable_snapshot() {
        let mut store = SnapshotStore::<u8>::default();
        let qualification = qualification(1);
        let mut attempts = 0;
        let first = SnapshotKey {
            qualification: qualification.clone(),
            content_revision: 41,
        };
        assert_eq!(
            *store
                .prepare_with(first, Size::from((100, 80)), || {
                    attempts += 1;
                    Ok::<u8, &str>(7)
                })
                .expect("first snapshot builds"),
            7
        );

        let replaced_client_buffer = SnapshotKey {
            qualification,
            content_revision: 42,
        };
        assert_eq!(
            *store
                .prepare_with(replaced_client_buffer, Size::from((100, 80)), || {
                    attempts += 1;
                    Ok::<u8, &str>(9)
                })
                .expect("the transition reuses its immutable snapshot"),
            7
        );
        assert_eq!(attempts, 1);
    }

    #[test]
    fn saturated_failure_latches_cannot_create_a_per_frame_retry_storm() {
        let mut store = SnapshotStore::<u8>::default();
        let mut attempts = 0usize;
        for generation in 1..=super::MAX_SNAPSHOT_ENTRIES as u64 {
            let key = SnapshotKey {
                qualification: qualification(generation),
                content_revision: 1,
            };
            assert!(matches!(
                store.prepare_with(key, Size::from((100, 80)), || {
                    attempts += 1;
                    Err::<u8, _>("renderer failure")
                }),
                Err(SnapshotPrepareError::Build(_))
            ));
        }
        assert_eq!(attempts, super::MAX_SNAPSHOT_ENTRIES);

        let overflow = SnapshotKey {
            qualification: qualification(super::MAX_SNAPSHOT_ENTRIES as u64 + 1),
            content_revision: 1,
        };
        assert!(matches!(
            store.prepare_with(overflow.clone(), Size::from((100, 80)), || {
                attempts += 1;
                Err::<u8, _>("renderer failure")
            }),
            Err(SnapshotPrepareError::Build(_))
        ));
        assert_eq!(attempts, super::MAX_SNAPSHOT_ENTRIES + 1);
        assert!(store.stats().failure_overflow_latched);

        for _ in 0..1_000 {
            assert!(matches!(
                store.prepare_with(overflow.clone(), Size::from((100, 80)), || {
                    attempts += 1;
                    Ok::<u8, &str>(1)
                }),
                Err(SnapshotPrepareError::Latched(
                    SnapshotFailureReason::EntryLimit
                ))
            ));
        }
        assert_eq!(attempts, super::MAX_SNAPSHOT_ENTRIES + 1);

        // Saturation has to be recoverable. A session whose transitions all
        // ended kept every one of their latches, and from there every later
        // animation in every family failed closed until the compositor was
        // restarted. Releasing one ended transition must return its slot and
        // clear the aggregate latch, and the next transition must get its own
        // honest attempt.
        let ended = qualification(1);
        store.release_failures(ended.view_id, ended.transition);
        assert!(!store.stats().failure_overflow_latched);
        assert_eq!(
            store.stats().failure_latches,
            super::MAX_SNAPSHOT_ENTRIES - 1
        );

        let later = SnapshotKey {
            qualification: qualification(super::MAX_SNAPSHOT_ENTRIES as u64 + 2),
            content_revision: 1,
        };
        assert_eq!(
            *store
                .prepare_with(later, Size::from((100, 80)), || {
                    attempts += 1;
                    Ok::<u8, &str>(3)
                })
                .expect("a released slot lets the next transition try"),
            3
        );
        assert_eq!(attempts, super::MAX_SNAPSHOT_ENTRIES + 2);
    }

    #[derive(Debug)]
    struct TestFence(Arc<AtomicBool>);

    impl Fence for TestFence {
        fn is_signaled(&self) -> bool {
            self.0.load(Ordering::SeqCst)
        }

        fn wait(&self) -> Result<(), Interrupted> {
            self.0.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn is_exportable(&self) -> bool {
            false
        }

        fn export(&self) -> Option<std::os::fd::OwnedFd> {
            None
        }
    }

    struct DropProbe(Arc<AtomicUsize>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn source_lease_outlives_the_offscreen_copy_fence() {
        let signaled = Arc::new(AtomicBool::new(false));
        let drops = Arc::new(AtomicUsize::new(0));
        let mut completion = SnapshotCopyCompletion::new(
            SyncPoint::from(TestFence(Arc::clone(&signaled))),
            DropProbe(Arc::clone(&drops)),
        );

        assert!(!completion.poll_ready());
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        signaled.store(true, Ordering::SeqCst);
        assert!(completion.poll_ready());
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn renderer_lab_prepares_isolated_alpha_preserving_textures_at_two_scales() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; renderer snapshot lab skipped");
            return;
        };

        for (scale, physical_clip) in [
            (
                1.0,
                Rectangle::<i32, Physical>::new((10, 20).into(), (4, 3).into()),
            ),
            (
                1.5,
                Rectangle::<i32, Physical>::new((15, 30).into(), (6, 5).into()),
            ),
        ] {
            let source = SolidColorRenderElement::new(
                Id::new(),
                physical_clip,
                CommitCounter::default(),
                Color32F::new(1.0, 0.0, 0.0, 0.5),
                Kind::Unspecified,
            );
            let (source_texture, source_sync) =
                render_snapshot_elements(&mut renderer, physical_clip, scale, &[source])
                    .expect("source snapshot renders");
            source_sync.wait().expect("source copy completes");
            assert_eq!(
                source_texture.size(),
                Size::<i32, smithay::utils::Buffer>::from((
                    physical_clip.size.w,
                    physical_clip.size.h,
                ))
            );
            let source_pixels = read_texture(&mut renderer, &source_texture);
            assert!(
                source_pixels
                    .chunks_exact(4)
                    .all(|pixel| { matches!(pixel, [255, 0, 0, 127 | 128]) }),
                "unexpected source pixels: {:?}",
                &source_pixels[..source_pixels.len().min(24)]
            );

            let destination = SolidColorRenderElement::new(
                Id::new(),
                physical_clip,
                CommitCounter::default(),
                Color32F::new(0.0, 0.0, 1.0, 1.0),
                Kind::Unspecified,
            );
            let (destination_texture, destination_sync) =
                render_snapshot_elements(&mut renderer, physical_clip, scale, &[destination])
                    .expect("destination snapshot renders independently");
            destination_sync.wait().expect("destination copy completes");
            assert_eq!(
                destination_texture.size(),
                Size::<i32, smithay::utils::Buffer>::from((
                    physical_clip.size.w,
                    physical_clip.size.h,
                ))
            );
            let destination_pixels = read_texture(&mut renderer, &destination_texture);
            assert!(
                destination_pixels
                    .chunks_exact(4)
                    .all(|pixel| pixel == [0, 0, 255, 255])
            );
            assert_ne!(source_pixels, destination_pixels);
        }
    }

    /// The arithmetic above decides the rectangle; this proves the rebased
    /// rectangle actually renders full of real pixels, with no transparent
    /// edge left where the requested clip and the cached frame disagreed.
    #[test]
    fn renderer_lab_rebases_a_shifted_cached_source_without_a_transparent_edge() {
        let _gpu = crate::rendering::RASTER_GPU
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(mut renderer) = surfaceless_renderer() else {
            eprintln!("EGL surfaceless rendering unavailable; cached-source lab skipped");
            return;
        };
        let requested = Rectangle::<i32, Physical>::new((10, 20).into(), (4, 3).into());
        let shifted = Rectangle::<i32, Physical>::new((12, 20).into(), (4, 3).into());
        let source = SolidColorRenderElement::new(
            Id::new(),
            shifted,
            CommitCounter::default(),
            Color32F::new(1.0, 0.0, 0.0, 1.0),
            Kind::Unspecified,
        );
        let cached_clip = cached_source_clip([shifted], Some(shifted), requested)
            .expect("the cached source is large enough");

        let (texture, sync) = render_snapshot_elements(&mut renderer, cached_clip, 1.0, &[source])
            .expect("shifted source snapshot renders");
        sync.wait().expect("shifted source copy completes");
        let pixels = read_texture(&mut renderer, &texture);

        assert!(
            pixels
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255]),
            "unexpected shifted source pixels: {pixels:?}"
        );
    }

    fn read_texture(renderer: &mut GlesRenderer, texture: &GlesTexture) -> Vec<u8> {
        let mapping = renderer
            .copy_texture(
                texture,
                Rectangle::from_size(texture.size()),
                smithay::backend::allocator::Fourcc::Abgr8888,
            )
            .expect("snapshot texture can be downloaded");
        renderer
            .map_texture(&mapping)
            .expect("snapshot texture can be mapped")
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
