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
    shell::{FrozenResizeContent, SceneResize, SceneViewImage, SurfaceDamagePolicy},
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
    /// window at the neighbour's density. It is also the only one that has the
    /// window to publish: a crossing resize starts with its rectangle wholly on
    /// the pacing output.
    owns_content: bool,
    /// True when no image of where the window came from exists anywhere.
    ///
    /// Such a transition draws its destination candidate in both halves; see
    /// where it is set for why the candidate rather than a copy of it.
    source_unavailable: bool,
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
    ) -> ResizeRenderOutcome {
        let key = entry_key(resize, output);
        self.live.insert(key.clone());
        if output.target != super::RenderTarget::Display {
            return ResizeRenderOutcome::from_accepted(
                self.render_accepted(renderer, resize, output),
            );
        }
        // An output the drawn rectangle does not reach contributes no pixels
        // to this frame, so a source frame it cannot build must not settle the
        // transition for every output.
        //
        // It is reached constantly. A crossing resize owns two outputs from the
        // moment it starts, but early in the travel its rectangle lies wholly
        // on the one pacing it, and the far output has neither an entry of its
        // own nor a cached image - a view a transition is drawing is not cached
        // from a live surface at all. Whichever output renders first therefore
        // decides: measured on a three-monitor desk, the far output rendered
        // first on the very first frame of every transition, failed there, and
        // the failure latched before the pacing output had produced the frame
        // it could have borrowed. Forty-one transitions, one failure each, no
        // second frame to recover on.
        //
        // Skipping quietly leaves the transition alive, so by the time the
        // rectangle does reach this output the sibling exists and the borrow in
        // `prepare_source` hands over the pacing output's own frame - the same
        // pixels, so the two halves agree across the seam.
        if !self.reaches(resize, output) {
            return ResizeRenderOutcome::Absent;
        }
        self.attempted.insert(key);
        match self.prepare(renderer, snapshots, views, resize, output) {
            Ok(element) => ResizeRenderOutcome::Element(Box::new(element)),
            Err(error) => {
                self.failed = true;
                // The output is part of the finding, not context. A crossing
                // resize is drawn on both of the outputs it owns and prepares
                // its own copy on each, so "which output asked" and "does the
                // source rectangle reach it" are the two facts that separate a
                // genuine renderer failure from an output being asked for an
                // image of something that is not on it.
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
                ResizeRenderOutcome::Failed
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
        // The source is the immutable previous frame; the destination is the
        // client's *current* candidate and must follow covering commits while
        // the transition is live. Asking every display frame and letting the
        // content revision decide reuse or replacement is what makes that true:
        // the snapshot store returns the same texture while the client is idle
        // and a fresh one once it has redrawn. Storing it as transition-entry
        // state instead froze whatever the client had on the transition's
        // earliest frame and kept it for the whole run.
        // A path that never submits the destination frame does not need one,
        // and a client that has not committed at its new geometry yet is the
        // ordinary state of a window arriving on another output: XWayland
        // round-trips a geometry change through the X server, so its window of
        // non-coverage is the longest, but any slow client reaches it.
        //
        // Requiring it unconditionally failed the whole element there, and the
        // outer fallback then draws the destination surface, its blur and its
        // borders at the target geometry while the client has no buffer to
        // fill them - an empty bordered box with a backdrop, which is exactly
        // what a reported XTerm crossing the seam looked like.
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
        let index = if let Some(index) = entry_index {
            index
        } else {
            // A view that has transited an output without ever settling on it
            // has no image anywhere: the monitor it came from retired its copy
            // when the window left, and the one it is passing through never
            // drew it live, because a transition has owned it the whole time.
            // Nothing can publish one either, since publishing needs a
            // successful prepare and preparing needs the image.
            //
            // Break that circle by animating from the destination candidate
            // instead. The geometry still travels; only the crossfade between
            // two client reflows is lost, which is the part that genuinely
            // needs an image of where the window came from.
            //
            // The candidate, not a copy of it. Cloning the destination texture
            // here froze whatever the client had at that instant, and the
            // clients this happens to are the slow ones - a GTK window
            // answering a burst of configures has cleared its surface and not
            // yet painted, so the frozen copy is a blank frame held for the
            // whole animation. The live candidate is refreshed each frame, so
            // the window fills in as the client draws.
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
            self.entries.push(ResizeEntry {
                source_unavailable,
                // The destination output, which is where the window ends up
                // and therefore where its image needs to live.
                //
                // This was briefly changed to the output the motion started on,
                // on the strength of a doc comment calling that "the pacing
                // output". It is not: `ResizeOutputOwnership::source` is fixed
                // for the whole run, so for a crossing move it names the
                // monitor being *left*. Publishing there means that output
                // retires the image as soon as the window has gone, while the
                // destination never publishes at all - so the next transition
                // finds an empty store and falls back to its destination frame.
                // A reported session took that fallback thirty-nine times.
                owns_content: key.output_name == resize.destination.output_name,
                key,
                source,
                accepted: None,
                pending: None,
            });
            self.entries.len() - 1
        };

        // A transition with no source image draws its destination candidate
        // for its whole run, in both halves. It is refreshed while the
        // transition is live, so a client still painting catches up on screen
        // rather than being held at the frame it happened to have when the
        // animation started.
        let frozen = match resize.frozen_content {
            FrozenResizeContent::Source if !self.entries[index].source_unavailable => self.entries
                [index]
                .source
                .as_ref()
                .ok_or(ResizeRenderError::MissingSourceFrame)?,
            // Only here is the destination actually submitted, so only here may
            // its absence fail the round.
            FrozenResizeContent::Source | FrozenResizeContent::Destination => destination
                .as_ref()
                .ok_or(ResizeRenderError::MissingDestinationFrame)?,
        };
        let content = Rectangle::new(
            resize.geometry_content.location.into(),
            resize.geometry_content.size.into(),
        );
        // The frame is cropped to the slot and then mapped into where the slot
        // is drawn. Those differ only while a residual opening transform is
        // decaying, or on the degraded path below, and then the mapping is a
        // uniform scale of one whole object - never a stretch of client content
        // to a slot it does not fit.
        //
        // A transition with no source image holds only the destination frame,
        // and that frame is the target size. A shrinking slot is larger than it
        // for the whole run, so cropping to the slot asks a small texture to
        // fill a larger one - which the coverage guard used to refuse, and which
        // cancelled the animation outright: twenty-six of twenty-six measured
        // cancellations in a reported session were this pair.
        //
        // The frame is repeated along its outermost row and column into the
        // difference instead. Scaling it to fit was tried and is much worse: a
        // non-uniform stretch is the one artifact the eye reads immediately,
        // because it is the client's own text that changes shape - a 630x272
        // frame drawn into a 492x672 slot squashes every glyph to 78% of its
        // width and 2.4 times its height, which is what "spaghetti" meant in
        // the report. A repeated edge keeps every glyph exactly as the client
        // drew it and puts the difference in a band of that frame's own
        // background, which is what a window given more room looks like before
        // it redraws. Drawing the frame at its natural size instead was tried
        // first and left the content inside a border still at the interpolated
        // size, with the background showing through between them; the texture
        // has to cover the slot, and repeating an edge is how it does that
        // without changing anything the client drew.
        let crop = Rectangle::new(
            resize.crop_content.location.into(),
            resize.crop_content.size.into(),
        );
        let physical_crop = physical_rect_from_rounded_edges(crop, output.geometry, output.scale);
        // How far the slot may exceed the frame being submitted. A mixed-axis
        // path is bounded by its changeover; a slot with no source image of its
        // own can reach the whole difference between the two ends, because it
        // starts at the source size and the only frame it has is the target.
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
        let (texture, sync) =
            render_frozen_content(renderer, frozen, physical_crop.size, extension)?;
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
        let image = views.content_image(resize.view_id.into(), &output.into());
        // The renderer's image of a view belongs to the renderer, not to an
        // output. A crossing resize is drawn on both of the outputs it owns,
        // and only the one pacing it ever held the window's pixels: early in
        // the travel the source rectangle lies wholly on that output, so the
        // far one has nothing of its own to snapshot. It also has no cached
        // image to relocate, because a view a transition is drawing is not
        // being cached from a live surface at all - measured on a three-monitor
        // desk, every failure reported `cached_image=None` on the far output
        // while the pacing output succeeded from its own entry.
        //
        // Borrow the pacing output's frame rather than failing. The caller
        // re-renders whatever this returns to the asking output's physical
        // crop, and that re-render is the conversion between their densities,
        // so a 1.5-scale frame reaching a 1.0-scale monitor resamples rather
        // than arriving at the wrong size.
        //
        // Only an output with genuinely nothing to snapshot takes this path,
        // and it is taken before the snapshot store is asked. Letting the
        // store fail here instead would latch the whole transition, which
        // would then refuse the pacing output too.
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
        snapshots
            .prepare_cached(renderer, descriptor, image)
            .map(|snapshot| snapshot.ordered_texture().clone())
            .map_err(ResizeRenderError::SourceSnapshot)
    }

    /// True while this output draws any part of the resize.
    ///
    /// Asked before anything is prepared, because an output that draws none of
    /// it has nothing to fail at.
    fn reaches(&self, resize: &SceneResize, output: SceneOutput<'_>) -> bool {
        let drawn = Rectangle::new(
            resize.geometry_outer.location.into(),
            resize.geometry_outer.size.into(),
        );
        drawn.intersection(output.geometry).is_some()
    }

    /// The source frame another output already prepared for this transition.
    ///
    /// Entries are keyed per output because each holds the window's pixels at
    /// its own density, but the frame itself is one image of one view, so an
    /// output that cannot build its own may use a sibling's.
    fn sibling_source_frame(&self, resize: &SceneResize, output_name: &str) -> Option<GlesTexture> {
        self.entries
            .iter()
            .find(|entry| {
                is_sibling_source(&entry.key, resize.view_id, resize.generation, output_name)
                    && entry.source.is_some()
            })
            .and_then(|entry| entry.source.clone())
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

/// What one output's attempt to draw a resize produced.
///
/// The three are genuinely different and collapsing any two of them is a
/// visible defect. `Failed` means show the ready presentation instead - the
/// destination surface, its blur and its borders, at the target geometry.
/// `Absent` means this output draws *nothing at all* for this resize, because
/// no part of it is here yet; taking the fallback there paints an empty
/// bordered box with a backdrop at a slot the window has not reached, which is
/// what a bordered window with no content in it actually is.
pub(super) enum ResizeRenderOutcome {
    Element(Box<SceneRenderElement>),
    /// Nothing of this resize is on this output. Not a failure.
    Absent,
    /// This output should present the ready target instead.
    Failed,
}

impl ResizeRenderOutcome {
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

/// True when `key` is the same transition on a different output.
///
/// The generation is part of it: two transitions on one view are two different
/// images, and borrowing across them would draw the window as it looked before
/// the round that replaced it. The output must differ because an entry for the
/// asking output is not a sibling - it is the entry the caller already looked
/// for and did not find.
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
        opacity_basis: 1.0,
        corner_radius: sweets_config::CornerRadius::default(),
        visual_epoch: 0,
        damage_policy: SurfaceDamagePolicy::Tracked,
    }
}

/// Copies `frozen` into a `physical_size` texture, repeating its outermost row
/// and column into whatever `frozen` does not cover.
///
/// `extension` is how far the caller's crop may legitimately leave the frame:
/// zero where one endpoint contains the other, and the forced shortfall of a
/// mixed-axis path, which travels straight and pays for it here rather than by
/// detouring its extent and opening desktop between itself and its neighbours.
/// Beyond that bound the frame is a partial image and is still rejected rather
/// than padded - the strip would then be repeated content standing in for
/// pixels the client really does have.
///
/// Repeating is not resampling. The image itself is copied 1:1 and only the
/// strip the client has not painted yet is filled, which is what a window given
/// more room looks like before it redraws.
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
    // Rounding slack on top of the path's own bound. The same constant gates
    // the cached source, so the image this receives can already be that much
    // short of its own request; asking for less here would reject frames the
    // producer deliberately admitted.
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
    // Magnifying a strip samples bilinearly, and these textures wrap, so a
    // source one texel wide runs past that texel's centre and blends toward
    // whatever is on the *opposite* edge of the image. Take a sliver ending
    // exactly at the outermost texel's centre instead: every sample then sits
    // between that texel and its inward neighbour, weighted almost entirely on
    // the edge, and none reaches the wrap.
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
    MissingDestinationFrame,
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

    use super::{ResizeEntryKey, is_sibling_source, render_frozen_content};
    use crate::rendering::animation_snapshot::render_snapshot_elements;

    /// A crossing resize is drawn on both outputs it owns, and only the one
    /// pacing it ever held the window's pixels. The far output must be able to
    /// borrow that frame, and must not borrow across transitions or from
    /// itself.
    ///
    /// The borrow alone is not enough, because whichever output renders first
    /// on a transition's first frame has no sibling yet; see `reaches`, which
    /// keeps that output from failing the transition before the frame it would
    /// borrow exists.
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
        // The asking output's own entry is what the caller already failed to
        // find, so it is never the sibling.
        assert!(!is_sibling_source(
            &key("DP-4", generation),
            view,
            generation,
            "DP-4"
        ));
        // Two transitions on one view are two different images; borrowing
        // across them would draw the window as it looked a round ago.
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

        let (full, full_sync) = render_frozen_content(&mut renderer, &source, (4, 2).into(), 0)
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

        let (cropped, cropped_sync) =
            render_frozen_content(&mut renderer, &source, (2, 2).into(), 0)
                .expect("frozen texture crops");
        cropped_sync.wait().expect("frozen crop completes");
        let cropped = read_texture(&mut renderer, &cropped);
        assert!(
            cropped
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );

        // A slot with no source image of its own can exceed the only frame it
        // has by the whole difference between the two ends, so the bound is
        // what says how far the edge may repeat - not a constant.
        let (wide, wide_sync) = render_frozen_content(&mut renderer, &source, (8, 2).into(), 4)
            .expect("a bounded edge repeat fills the slot");
        wide_sync.wait().expect("wide edge repeat completes");
        let wide = read_texture(&mut renderer, &wide);
        assert_eq!(
            wide.chunks_exact(4)
                .filter(|pixel| *pixel == [255, 0, 0, 255])
                .count(),
            4,
            "the image itself is copied 1:1, never resampled"
        );
        assert_eq!(
            wide.chunks_exact(4)
                .filter(|pixel| *pixel == [0, 255, 0, 255])
                .count(),
            12,
            "the outermost column fills the remaining four, without bleeding"
        );
        assert!(
            render_frozen_content(&mut renderer, &source, (8, 2).into(), 1).is_err(),
            "beyond the bound a frame is a partial image, not an unpainted strip"
        );

        // The bound is the path's own extension plus the rounding slack the
        // cached source is admitted under, so those two never disagree about
        // which frame is partial.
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
