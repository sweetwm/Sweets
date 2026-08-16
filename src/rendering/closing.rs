use std::collections::{HashMap, HashSet};

use smithay::{
    backend::renderer::{
        ErasedContextId, Renderer,
        element::memory::MemoryRenderBuffer,
        gles::{GlesRenderer, GlesTexture},
    },
    utils::{Logical, Rectangle},
};
use tracing::warn;

use crate::{
    animation::TransitionGeneration, desktop::ViewId, layout::LayoutRect, shell::SceneCloseFade,
};

use super::{
    RenderTarget, SceneOutput, SceneRenderElement,
    animation_snapshot::{SnapshotRenderError, render_snapshot_elements},
    geometry::physical_rect_from_rounded_edges,
    resize::resize_texture_element,
    snapshot::CloseSnapshotCache,
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct CloseObjectQualification {
    renderer_context: ErasedContextId,
    output_name: String,
    output_geometry: Rectangle<i32, Logical>,
    output_scale_bits: u64,
    output_transform: smithay::utils::Transform,
    outer: LayoutRect,
}

struct CachedCloseObject {
    qualification: CloseObjectQualification,
    texture: GlesTexture,
}

#[derive(Default)]
pub(super) struct ClosingRenderCache {
    active: HashMap<(ViewId, TransitionGeneration), String>,
    live: HashSet<(ViewId, TransitionGeneration)>,
    objects: HashMap<(ViewId, TransitionGeneration), CachedCloseObject>,
}

impl ClosingRenderCache {
    pub(super) fn begin_frame(&mut self, output_name: &str) {
        self.live.retain(|key| {
            self.active
                .get(key)
                .is_some_and(|output| output != output_name)
        });
    }

    pub(super) fn render(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &CloseSnapshotCache,
        close: &SceneCloseFade,
        output: SceneOutput<'_>,
        white: &MemoryRenderBuffer,
    ) -> Option<Vec<SceneRenderElement>> {
        if close.effect == sweets_config::WindowAnimationType::Fade {
            return snapshots.render(renderer, close.view_id, close.alpha, output.scale, white);
        }

        let key = (close.view_id, close.generation);
        self.live.insert(key);
        self.active.insert(key, close.output_name.clone());
        match self.render_transform(renderer, snapshots, close, output, white) {
            Ok(element) => Some(vec![element]),
            Err(error) => {
                warn!(
                    view = ?close.view_id,
                    generation = close.generation.get(),
                    %error,
                    "window closing transform fell back to immediate release"
                );
                None
            }
        }
    }

    fn render_transform(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &CloseSnapshotCache,
        close: &SceneCloseFade,
        output: SceneOutput<'_>,
        white: &MemoryRenderBuffer,
    ) -> Result<SceneRenderElement, CloseRenderError> {
        if close.outer.size.0 <= 0
            || close.outer.size.1 <= 0
            || close.geometry_outer.size.0 <= 0
            || close.geometry_outer.size.1 <= 0
        {
            return Err(CloseRenderError::InvalidGeometry);
        }
        let key = (close.view_id, close.generation);
        let qualification = CloseObjectQualification {
            renderer_context: renderer.context_id().erased(),
            output_name: close.output_name.clone(),
            output_geometry: output.geometry,
            output_scale_bits: output.scale.to_bits(),
            output_transform: output.transform,
            outer: close.outer,
        };
        let rebuild = self
            .objects
            .get(&key)
            .is_none_or(|cached| cached.qualification != qualification);
        if rebuild {
            let elements = snapshots
                .render(renderer, close.view_id, 1.0, output.scale, white)
                .ok_or(CloseRenderError::MissingSnapshot)?;
            if elements.is_empty() {
                return Err(CloseRenderError::MissingSnapshot);
            }
            let outer = Rectangle::new(close.outer.location.into(), close.outer.size.into());
            let physical_outer =
                physical_rect_from_rounded_edges(outer, output.geometry, output.scale);
            let (texture, _sync) =
                render_snapshot_elements(renderer, physical_outer, output.scale, &elements)
                    .map_err(CloseRenderError::Composition)?;
            self.objects.insert(
                key,
                CachedCloseObject {
                    qualification,
                    texture,
                },
            );
        }
        let texture = self
            .objects
            .get(&key)
            .map(|cached| cached.texture.clone())
            .ok_or(CloseRenderError::MissingSnapshot)?;
        resize_texture_element(
            renderer,
            texture,
            Rectangle::new(
                close.geometry_outer.location.into(),
                close.geometry_outer.size.into(),
            ),
            close.alpha,
            sweets_config::CornerRadius::default(),
            output,
        )
        .ok_or(CloseRenderError::Mapping)
    }

    pub(super) fn finish_frame(&mut self, output_name: &str, target: RenderTarget) {
        if target != RenderTarget::Display {
            return;
        }
        let retired = retired_close_objects(&self.active, &self.live, output_name);
        for key in retired {
            self.active.remove(&key);
            self.objects.remove(&key);
        }
    }
}

fn retired_close_objects(
    active: &HashMap<(ViewId, TransitionGeneration), String>,
    live: &HashSet<(ViewId, TransitionGeneration)>,
    output_name: &str,
) -> Vec<(ViewId, TransitionGeneration)> {
    active
        .iter()
        .filter_map(|(key, output)| (output == output_name && !live.contains(key)).then_some(*key))
        .collect()
}

#[derive(Debug)]
enum CloseRenderError {
    InvalidGeometry,
    MissingSnapshot,
    Composition(SnapshotRenderError),
    Mapping,
}

impl std::fmt::Display for CloseRenderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidGeometry => formatter.write_str("invalid closing geometry"),
            Self::MissingSnapshot => formatter.write_str("detached close snapshot is unavailable"),
            Self::Composition(error) => {
                write!(
                    formatter,
                    "whole-window close object is unavailable: {error}"
                )
            }
            Self::Mapping => formatter.write_str("closing texture mapping is unavailable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use crate::{animation::TransitionGeneration, desktop::ViewId};

    use super::retired_close_objects;

    #[test]
    fn detached_close_objects_retire_only_after_their_own_output_frame() {
        let first = (ViewId::for_test(1), TransitionGeneration::FIRST);
        let second = (ViewId::for_test(2), TransitionGeneration::FIRST.next());
        let other_output = (
            ViewId::for_test(3),
            TransitionGeneration::FIRST.next().next(),
        );
        let active = HashMap::from([
            (first, String::from("DP-1")),
            (second, String::from("DP-1")),
            (other_output, String::from("DP-2")),
        ]);
        let live = HashSet::from([second]);

        assert_eq!(retired_close_objects(&active, &live, "DP-1"), vec![first]);
        assert_eq!(
            retired_close_objects(&active, &live, "DP-2"),
            vec![other_output]
        );
    }
}
