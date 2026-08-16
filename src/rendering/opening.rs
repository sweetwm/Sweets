use std::collections::{HashMap, HashSet};

use smithay::{
    backend::renderer::gles::{GlesRenderer, GlesTexture},
    utils::{Logical, Rectangle},
};
use tracing::warn;

use crate::{
    animation::TransitionGeneration,
    desktop::ViewId,
    shell::{SceneOpenFade, SurfaceDamagePolicy},
};

use super::{
    RenderTarget, SceneOutput, SceneRenderElement,
    animation_snapshot::{
        AnimationSnapshotCache, AnimationSnapshotError, AnimationSnapshotRole,
        CachedAnimationSnapshotRequest, SceneAnimationSnapshotRequest,
    },
    resize::resize_texture_element,
};

#[derive(Default)]
pub(super) struct OpeningRenderCache {
    active: HashMap<(ViewId, TransitionGeneration), String>,
    live: HashSet<(ViewId, TransitionGeneration)>,
    pending: HashMap<(ViewId, TransitionGeneration), PendingOpeningTexture>,
    failed: bool,
}

struct PendingOpeningTexture {
    output_name: String,
    texture: GlesTexture,
    content: Rectangle<i32, Logical>,
    output_geometry: Rectangle<i32, Logical>,
    output_scale: f64,
    opacity: f32,
    radius: sweets_config::CornerRadius,
}

impl OpeningRenderCache {
    pub(super) fn begin_frame(&mut self, output_name: &str) {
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
        open: &SceneOpenFade,
        output: SceneOutput<'_>,
    ) -> Option<SceneRenderElement> {
        let key = (open.view_id, open.generation);
        self.live.insert(key);
        self.active
            .insert(key, open.destination.output_name.clone());
        match prepare(renderer, snapshots, open, output) {
            Ok((element, texture)) => {
                if output.target == RenderTarget::Display {
                    self.pending.insert(
                        key,
                        PendingOpeningTexture {
                            output_name: open.destination.output_name.clone(),
                            texture,
                            content: Rectangle::new(
                                open.content.location.into(),
                                open.content.size.into(),
                            ),
                            output_geometry: output.geometry,
                            output_scale: output.scale,
                            opacity: (open.opacity * open.fade).clamp(0.0, 1.0),
                            radius: open.radius,
                        },
                    );
                }
                Some(element)
            }
            Err(error) => {
                if output.target == RenderTarget::Display {
                    self.failed = true;
                    warn!(
                        view = ?open.view_id,
                        generation = open.generation.get(),
                        %error,
                        "window opening fade fell back to the complete mapped presentation"
                    );
                }
                None
            }
        }
    }

    pub(super) fn finish_frame(
        &mut self,
        snapshots: &mut AnimationSnapshotCache,
        output_name: &str,
        target: RenderTarget,
    ) {
        if target != RenderTarget::Display {
            return;
        }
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
        }
        snapshots.maintain();
    }

    pub(super) fn accept_output(
        &mut self,
        renderer: &GlesRenderer,
        close: &super::snapshot::CloseSnapshotCache,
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
            close.replace_accepted_content(
                renderer,
                super::snapshot::SnapshotContentReplacement {
                    view_id: key.0,
                    texture: pending.texture,
                    content: pending.content,
                    output_geometry: pending.output_geometry,
                    output_scale: pending.output_scale,
                    opacity: pending.opacity,
                    radius: pending.radius,
                },
            );
        }
    }

    pub(super) fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    pub(super) const fn has_failed(&self) -> bool {
        self.failed
    }
}

fn prepare(
    renderer: &mut GlesRenderer,
    snapshots: &mut AnimationSnapshotCache,
    open: &SceneOpenFade,
    output: SceneOutput<'_>,
) -> Result<(SceneRenderElement, GlesTexture), OpeningRenderError> {
    if open.content.size.0 <= 0 || open.content.size.1 <= 0 {
        return Err(OpeningRenderError::InvalidGeometry);
    }
    let mut scene = open.destination.clone();
    scene.opacity = 1.0;
    scene.rounding = None;
    scene.protocol_blur = None;
    scene.snapshot_owner = None;
    let descriptor = CachedAnimationSnapshotRequest {
        view_id: open.view_id,
        transition: open.generation,
        role: AnimationSnapshotRole::Destination,
        output_name: open.destination.output_name.clone(),
        outer: open.outer,
        content: open.content,
        // Refresh only when a newer complete client tree is committed. Each
        // submitted frame still owns one coherent offscreen representation
        content_revision: open.content_revision,
        output_geometry: output.geometry,
        output_scale: output.scale,
        output_transform: output.transform,
        opacity_basis: 1.0,
        corner_radius: open.radius,
        visual_epoch: 0,
        damage_policy: SurfaceDamagePolicy::Tracked,
    };
    let texture: GlesTexture = snapshots
        .prepare_scene(
            renderer,
            SceneAnimationSnapshotRequest { descriptor, scene },
        )
        .map(|snapshot| snapshot.ordered_texture().clone())
        .map_err(OpeningRenderError::Snapshot)?;
    let element = resize_texture_element(
        renderer,
        texture.clone(),
        smithay::utils::Rectangle::new(open.content.location.into(), open.content.size.into()),
        (open.opacity * open.fade).clamp(0.0, 1.0),
        open.radius,
        output,
    )
    .ok_or(OpeningRenderError::Shader)?;
    Ok((element, texture))
}

#[derive(Debug)]
enum OpeningRenderError {
    InvalidGeometry,
    Snapshot(AnimationSnapshotError),
    Shader,
}

impl std::fmt::Display for OpeningRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGeometry => formatter.write_str("invalid opening geometry"),
            Self::Snapshot(error) => write!(formatter, "opening snapshot is unavailable: {error}"),
            Self::Shader => formatter.write_str("opening rounding shader is unavailable"),
        }
    }
}
