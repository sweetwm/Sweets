use std::collections::{HashMap, HashSet};

use smithay::{
    backend::renderer::{
        element::{texture::TextureBuffer, utils::CropRenderElement},
        gles::{GlesError, GlesRenderer, GlesTexture},
        utils::CommitCounter,
    },
    utils::{Logical, Physical, Rectangle, Transform},
};
use tracing::{debug, warn};

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    shell::{SceneOpenFade, SceneViewImage},
};

use super::{
    RenderTarget, SceneOutput, SceneRenderElement,
    animation_snapshot::{
        AnimationSnapshotCache, AnimationSnapshotError, AnimationSnapshotRole,
        CachedAnimationSnapshotRequest, SceneAnimationSnapshotRequest, SnapshotRenderError,
    },
    geometry::physical_rect_from_rounded_edges,
    prepare_border_element,
    resize::{TransitionRenderOutcome, resize_texture_element, texture_clipped_away},
    snapshot::pixel_texture,
    upload::FillPixel,
};

#[derive(Default)]
pub(super) struct OpeningRenderCache {
    active: HashMap<(ViewId, TransitionGeneration), String>,
    live: HashSet<(ViewId, TransitionGeneration)>,
    pending: HashMap<(ViewId, TransitionGeneration), PendingOpeningTexture>,
    transform_objects: HashMap<(ViewId, TransitionGeneration), CachedTransformObject>,
    /// shader openings already logged as drawn with the fade instead
    shader_fallbacks: HashSet<(ViewId, TransitionGeneration)>,
    failed: bool,
}

struct PendingOpeningTexture {
    output_name: String,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    space: super::snapshot::SnapshotOutputSpace,
    opacity: f32,
    radius: sweets_config::CornerRadius,
    whole_object: bool,
    resize_source: Option<OpeningResizeSource>,
}

struct OpeningResizeSource {
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TransformQualification {
    output_name: String,
    output_geometry: Rectangle<i32, Logical>,
    output_scale_bits: u64,
    output_transform: smithay::utils::Transform,
    outer: crate::layout::LayoutRect,
    content: crate::layout::LayoutRect,
    content_revision: u64,
    visual_epoch: u64,
    border_commits: Vec<CommitCounter>,
}

struct CachedTransformObject {
    qualification: TransformQualification,
    texture: GlesTexture,
    content: GlesTexture,
    /// the object over its shadow, built the first time a shader draws it
    shaded: Option<ShadedObject>,
}

#[derive(Clone)]
struct ShadedObject {
    texture: GlesTexture,
    bounds: Rectangle<i32, Physical>,
}

impl OpeningRenderCache {
    pub(super) fn begin_frame(&mut self, output_name: &str) {
        self.discard_pending(output_name);
        self.live.retain(|key| {
            self.active
                .get(key)
                .is_some_and(|output| output != output_name)
        });
        self.failed = false;
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        fill: &FillPixel,
        open: &SceneOpenFade,
        output: SceneOutput<'_>,
        frame_output: &str,
    ) -> TransitionRenderOutcome {
        let key = (open.view_id, open.generation);
        self.live.insert(key);
        self.active.insert(key, frame_output.to_owned());
        let prepared = match open.effect {
            sweets_config::WindowAnimationType::Fade => {
                prepare_fade(renderer, snapshots, open, output)
            }
            sweets_config::WindowAnimationType::Zoom => {
                self.prepare_transform(renderer, snapshots, fill, open, output)
            }
            sweets_config::WindowAnimationType::Slide
            | sweets_config::WindowAnimationType::Shader => {
                self.prepare_transform(renderer, snapshots, fill, open, output)
            }
        };
        match prepared {
            Ok(prepared) => {
                if output.target == RenderTarget::Display && prepared.element.is_some() {
                    self.pending.insert(
                        key,
                        PendingOpeningTexture {
                            output_name: open.destination.output_name.clone(),
                            texture: prepared.accepted_texture,
                            content: prepared.accepted_geometry,
                            space: output.into(),
                            opacity: prepared.accepted_opacity,
                            radius: prepared.accepted_radius,
                            whole_object: prepared.whole_object,
                            resize_source: prepared.resize_source,
                        },
                    );
                }
                prepared
                    .element
                    .map_or(TransitionRenderOutcome::Absent, |element| {
                        TransitionRenderOutcome::Element(Box::new(element))
                    })
            }
            Err(error) => {
                if output.target == RenderTarget::Display {
                    self.failed = true;
                    warn!(
                        view = ?open.view_id,
                        generation = open.generation.get(),
                        %error,
                        "window opening effect fell back to the complete mapped presentation"
                    );
                }
                TransitionRenderOutcome::Failed
            }
        }
    }

    fn prepare_transform(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &mut AnimationSnapshotCache,
        fill: &FillPixel,
        open: &SceneOpenFade,
        output: SceneOutput<'_>,
    ) -> Result<PreparedOpening, OpeningRenderError> {
        if open.outer.size.0 <= 0
            || open.outer.size.1 <= 0
            || open.geometry_outer.size.0 <= 0
            || open.geometry_outer.size.1 <= 0
        {
            return Err(OpeningRenderError::InvalidGeometry);
        }
        let key = (open.view_id, open.generation);
        let qualification = TransformQualification {
            output_name: open.destination.output_name.clone(),
            output_geometry: output.geometry,
            output_scale_bits: output.scale.to_bits(),
            output_transform: output.transform,
            outer: open.outer,
            content: open.content,
            content_revision: open.content_revision,
            visual_epoch: open.visual_epoch,
            border_commits: open
                .fallback_borders
                .iter()
                .map(|border| border.commit)
                .chain(open.fallback_dim.iter().map(|dim| dim.commit))
                .chain(open.fallback_shadow.iter().map(|shadow| shadow.commit))
                .collect(),
        };
        let rebuild = self
            .transform_objects
            .get(&key)
            .is_none_or(|cached| cached.qualification != qualification);
        let content_rect = Rectangle::new(open.content.location.into(), open.content.size.into());
        if rebuild {
            let content = prepare_content_texture(renderer, snapshots, open, output)?;
            let content_element = resize_texture_element(
                renderer,
                content.clone(),
                content_rect,
                open.opacity,
                open.radius,
                output,
                None,
            )
            .ok_or(OpeningRenderError::Shader)?;
            // the dim is composited above the content and the border beside
            // it, so it leads the list a whole-object opening renders into its
            // own texture
            let mut elements = Vec::new();
            if let Some(dim) = &open.fallback_dim {
                match prepare_border_element(renderer, fill, dim, output) {
                    Ok(Some(prepared)) => elements.push(prepared.element.into()),
                    Ok(None) => {}
                    Err(error) => return Err(OpeningRenderError::Border(error)),
                }
            }
            let content_index = elements.len();
            elements.push(content_element);
            for border in &open.fallback_borders {
                match prepare_border_element(renderer, fill, border, output) {
                    Ok(Some(prepared)) => {
                        if let Some(SceneRenderElement::RoundedSnapshotTexture(texture)) =
                            elements.get_mut(content_index)
                            && let Some((shape, radius)) = prepared.ring
                            && let Some(alpha) =
                                super::window_ring_alpha(border, content_rect, open.radius, output)
                            && texture.pair_with_border(shape, radius, alpha)
                        {
                            // Compose the shared edge before fading the whole zoom texture.
                            elements.insert(content_index, prepared.element.into());
                        } else {
                            elements.push(prepared.element.into());
                        }
                    }
                    Ok(None) => {}
                    Err(error) => return Err(OpeningRenderError::Border(error)),
                }
            }
            let outer = Rectangle::new(open.outer.location.into(), open.outer.size.into());
            let physical_outer =
                physical_rect_from_rounded_edges(outer, output.geometry, output.scale);
            let (texture, _sync) = super::animation_snapshot::render_snapshot_elements(
                renderer,
                physical_outer,
                output.scale,
                &elements,
            )
            .map_err(OpeningRenderError::Composition)?;
            self.transform_objects.insert(
                key,
                CachedTransformObject {
                    qualification: qualification.clone(),
                    texture,
                    content,
                    shaded: None,
                },
            );
        }
        let (texture, content) = self
            .transform_objects
            .get(&key)
            .map(|cached| (cached.texture.clone(), cached.content.clone()))
            .ok_or(OpeningRenderError::InvalidGeometry)?;
        let geometry = Rectangle::new(
            open.geometry_outer.location.into(),
            open.geometry_outer.size.into(),
        );
        let element = if open.effect == sweets_config::WindowAnimationType::Shader {
            self.shader_element(renderer, fill, open, output, &texture, geometry)?
        } else if texture_clipped_away(geometry, open.clip, output) {
            None
        } else {
            Some(
                resize_texture_element(
                    renderer,
                    texture.clone(),
                    geometry,
                    open.fade,
                    sweets_config::CornerRadius::default(),
                    output,
                    open.clip,
                )
                .ok_or(OpeningRenderError::Shader)?,
            )
        };
        Ok(PreparedOpening {
            element,
            accepted_texture: texture,
            accepted_geometry: geometry,
            // a shader hands its visibility to the close instead of baking it in
            accepted_opacity: if open.effect == sweets_config::WindowAnimationType::Shader {
                1.0
            } else {
                open.fade.clamp(0.0, 1.0)
            },
            accepted_radius: sweets_config::CornerRadius::default(),
            whole_object: true,
            resize_source: Some(OpeningResizeSource {
                texture: content,
                content: content_rect,
            }),
        })
    }

    /// the shader's draw of the object and its shadow, or a fade of both when
    /// this renderer has no program
    fn shader_element(
        &mut self,
        renderer: &mut GlesRenderer,
        fill: &FillPixel,
        open: &SceneOpenFade,
        output: SceneOutput<'_>,
        texture: &GlesTexture,
        window: Rectangle<i32, Logical>,
    ) -> Result<Option<SceneRenderElement>, OpeningRenderError> {
        let shaded = self.shaded_object(renderer, fill, open, output, texture, window)?;
        let Some(program) = self.shader_program(renderer, open) else {
            let crop = open.clip.map_or(Some(shaded.bounds), |clip| {
                shaded.bounds.intersection(physical_rect_from_rounded_edges(
                    clip,
                    output.geometry,
                    output.scale,
                ))
            });
            let Some(crop) = crop.filter(|crop| !crop.is_empty()) else {
                return Ok(None);
            };
            let buffer =
                TextureBuffer::from_texture(renderer, shaded.texture, 1, Transform::Normal, None);
            let element = pixel_texture(
                &buffer,
                shaded.bounds.size,
                shaded.bounds,
                open.fade,
                output.scale,
            )
            .ok_or(OpeningRenderError::Shader)?;
            return Ok(CropRenderElement::from_element(element, output.scale, crop).map(Into::into));
        };
        Ok(super::animation_shader::element(
            renderer,
            super::animation_shader::ShaderFrame {
                program,
                texture: shaded.texture,
                texture_bounds: shaded.bounds,
                window,
                visibility: open.fade,
                direction: 1.0,
                seed: super::animation_shader::seed(open.view_id.number()),
                clip: open.clip,
            },
            output,
        ))
    }

    /// composites the cached object over its shadow once per qualification
    fn shaded_object(
        &mut self,
        renderer: &mut GlesRenderer,
        fill: &FillPixel,
        open: &SceneOpenFade,
        output: SceneOutput<'_>,
        texture: &GlesTexture,
        window: Rectangle<i32, Logical>,
    ) -> Result<ShadedObject, OpeningRenderError> {
        let key = (open.view_id, open.generation);
        if let Some(shaded) = self
            .transform_objects
            .get(&key)
            .and_then(|cached| cached.shaded.clone())
        {
            return Ok(shaded);
        }
        let mut elements = vec![
            resize_texture_element(
                renderer,
                texture.clone(),
                window,
                1.0,
                sweets_config::CornerRadius::default(),
                output,
                None,
            )
            .ok_or(OpeningRenderError::Shader)?,
        ];
        if let Some(shadow) = &open.fallback_shadow {
            match prepare_border_element(renderer, fill, shadow, output) {
                Ok(Some(prepared)) => elements.push(prepared.element.into()),
                Ok(None) => {}
                Err(error) => return Err(OpeningRenderError::Border(error)),
            }
        }
        let physical = physical_rect_from_rounded_edges(window, output.geometry, output.scale);
        let bounds = elements.iter().fold(physical, |bounds, element| {
            use smithay::backend::renderer::element::Element;
            bounds.merge(element.geometry(output.scale.into()))
        });
        let (shaded_texture, _sync) = super::animation_snapshot::render_snapshot_elements(
            renderer,
            bounds,
            output.scale,
            &elements,
        )
        .map_err(OpeningRenderError::Composition)?;
        let shaded = ShadedObject {
            texture: shaded_texture,
            bounds,
        };
        if let Some(cached) = self.transform_objects.get_mut(&key) {
            cached.shaded = Some(shaded.clone());
        }
        Ok(shaded)
    }

    /// this renderer's `window_open` program, or `None` to draw the fade
    fn shader_program(
        &mut self,
        renderer: &GlesRenderer,
        open: &SceneOpenFade,
    ) -> Option<smithay::backend::renderer::gles::GlesTexProgram> {
        let program = super::animation_shader::window_open_program(renderer);
        if program.is_none()
            && self
                .shader_fallbacks
                .insert((open.view_id, open.generation))
        {
            debug!(
                view = ?open.view_id,
                generation = open.generation.get(),
                "shader opening drawn as a fade: no window_open program on this renderer"
            );
        }
        program
    }

    pub(super) fn finish_frame(
        &mut self,
        snapshots: &mut AnimationSnapshotCache,
        output_name: &str,
    ) {
        let retired = self
            .active
            .iter()
            .filter_map(|(key, output)| {
                (output == output_name && !self.live.contains(key)).then_some(*key)
            })
            .collect::<Vec<_>>();
        for (view, generation) in retired {
            snapshots.release_transition(view, generation);
            self.active.remove(&(view, generation));
            self.transform_objects.remove(&(view, generation));
            self.shader_fallbacks.remove(&(view, generation));
        }
        snapshots.maintain();
    }

    pub(super) fn accept_output(
        &mut self,
        renderer: &GlesRenderer,
        views: &super::snapshot::ViewImageCache,
        output_name: &str,
    ) {
        let accepted = self
            .pending
            .keys()
            .copied()
            .filter(|key| {
                self.pending
                    .get(key)
                    .is_some_and(|pending| pending.output_name == output_name)
            })
            .collect::<Vec<_>>();
        for key in accepted {
            let Some(pending) = self.pending.remove(&key) else {
                continue;
            };
            let replacement = super::snapshot::SnapshotContentReplacement {
                view_id: key.0,
                texture: pending.texture,
                content: pending.content,
                space: pending.space.clone(),
                opacity: pending.opacity,
                radius: pending.radius,
            };
            // a resize superseding this opening interpolates from the alpha it
            // was accepted at, so the copy it samples must be opaque
            let resize_source =
                pending
                    .resize_source
                    .map(|source| super::snapshot::SnapshotContentReplacement {
                        view_id: key.0,
                        texture: source.texture,
                        content: source.content,
                        space: pending.space.clone(),
                        opacity: 1.0,
                        radius: sweets_config::CornerRadius::default(),
                    });
            if pending.whole_object {
                views.replace_accepted_whole_object(renderer, replacement, resize_source);
            } else {
                views.replace_accepted_content(renderer, replacement, resize_source);
            }
        }
    }

    pub(super) fn discard_pending(&mut self, output_name: &str) {
        self.pending
            .retain(|_, pending| pending.output_name != output_name);
    }

    pub(super) fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    pub(super) const fn has_failed(&self) -> bool {
        self.failed
    }
}

struct PreparedOpening {
    /// "none" when the scenes clip leaves nothing of it on this output
    element: Option<SceneRenderElement>,
    accepted_texture: GlesTexture,
    accepted_geometry: Rectangle<i32, Logical>,
    accepted_opacity: f32,
    accepted_radius: sweets_config::CornerRadius,
    whole_object: bool,
    resize_source: Option<OpeningResizeSource>,
}

fn prepare_fade(
    renderer: &mut GlesRenderer,
    snapshots: &mut AnimationSnapshotCache,
    open: &SceneOpenFade,
    output: SceneOutput<'_>,
) -> Result<PreparedOpening, OpeningRenderError> {
    if open.content.size.0 <= 0 || open.content.size.1 <= 0 {
        return Err(OpeningRenderError::InvalidGeometry);
    }
    let texture = prepare_content_texture(renderer, snapshots, open, output)?;
    let content = Rectangle::new(open.content.location.into(), open.content.size.into());
    let element = if texture_clipped_away(content, open.clip, output) {
        None
    } else {
        Some(
            resize_texture_element(
                renderer,
                texture.clone(),
                content,
                (open.opacity * open.fade).clamp(0.0, 1.0),
                open.radius,
                output,
                open.clip,
            )
            .ok_or(OpeningRenderError::Shader)?,
        )
    };
    Ok(PreparedOpening {
        element,
        accepted_texture: texture.clone(),
        accepted_geometry: content,
        accepted_opacity: (open.opacity * open.fade).clamp(0.0, 1.0),
        accepted_radius: open.radius,
        whole_object: false,
        // the same pixels without the fade, so a resize taking this opening
        // over interpolates the alpha itself instead of compounding it
        resize_source: Some(OpeningResizeSource { texture, content }),
    })
}

fn prepare_content_texture(
    renderer: &mut GlesRenderer,
    snapshots: &mut AnimationSnapshotCache,
    open: &SceneOpenFade,
    output: SceneOutput<'_>,
) -> Result<GlesTexture, OpeningRenderError> {
    let mut scene = open.destination.clone();
    scene.opacity = 1.0;
    scene.rounding = None;
    scene.protocol_blur = None;
    scene.image = SceneViewImage::Unrelated;
    let descriptor = CachedAnimationSnapshotRequest {
        view_id: open.view_id,
        transition: open.generation,
        role: AnimationSnapshotRole::Destination,
        output_name: open.destination.output_name.clone(),
        outer: open.outer,
        content: open.content,
        // refresh only when a newer complete client tree is committed. Each
        // submitted frame still owns one coherent offscreen representation.
        content_revision: open.content_revision,
        output_geometry: output.geometry,
        output_scale: output.scale,
        output_transform: output.transform,
        visual_epoch: 0,
    };
    snapshots
        .prepare_scene(
            renderer,
            SceneAnimationSnapshotRequest { descriptor, scene },
        )
        .map(|snapshot| snapshot.ordered_texture().clone())
        .map_err(OpeningRenderError::Snapshot)
}

#[derive(Debug)]
enum OpeningRenderError {
    InvalidGeometry,
    Snapshot(AnimationSnapshotError),
    Composition(SnapshotRenderError),
    Border(GlesError),
    Shader,
}

impl std::fmt::Display for OpeningRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGeometry => formatter.write_str("invalid opening geometry"),
            Self::Snapshot(error) => write!(formatter, "opening snapshot is unavailable: {error}"),
            Self::Composition(error) => {
                write!(
                    formatter,
                    "whole-window opening object is unavailable: {error}"
                )
            }
            Self::Border(error) => write!(formatter, "opening border preparation failed: {error}"),
            Self::Shader => formatter.write_str("opening rounding shader is unavailable"),
        }
    }
}
