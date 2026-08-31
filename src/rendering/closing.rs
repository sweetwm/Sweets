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
    animation::TransitionGeneration,
    layout::LayoutRect,
    shell::{ImageId, SceneCloseFade},
};

use super::{
    RenderTarget, SceneOutput, SceneRenderElement,
    animation_snapshot::{SnapshotRenderError, render_snapshot_elements},
    geometry::physical_rect_from_rounded_edges,
    resize::resize_texture_element,
    snapshot::ViewImageCache,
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
    /// The rectangle the object was composited over, which is `close.outer`
    /// grown to whatever the snapshot's elements actually cover.
    bounds: Rectangle<i32, Logical>,
}

/// `bounds` back in logical coordinates, rounded outward so nothing is lost.
fn logical_bounds(
    bounds: Rectangle<i32, smithay::utils::Physical>,
    output_geometry: Rectangle<i32, Logical>,
    scale: f64,
) -> Rectangle<i32, Logical> {
    let map = |value: i32, round_up: bool| {
        let scaled = f64::from(value) / scale;
        (if round_up {
            scaled.ceil()
        } else {
            scaled.floor()
        }) as i32
    };
    let left = map(bounds.loc.x, false) + output_geometry.loc.x;
    let top = map(bounds.loc.y, false) + output_geometry.loc.y;
    let right = map(bounds.loc.x.saturating_add(bounds.size.w), true) + output_geometry.loc.x;
    let bottom = map(bounds.loc.y.saturating_add(bounds.size.h), true) + output_geometry.loc.y;
    Rectangle::new(
        (left, top).into(),
        (right.saturating_sub(left), bottom.saturating_sub(top)).into(),
    )
}

/// `bounds` under the same whole-object transform that takes `outer` to
/// `geometry`, so growing the composite moves its destination with it.
fn transformed_bounds(
    bounds: Rectangle<i32, Logical>,
    outer: crate::layout::LayoutRect,
    geometry: crate::layout::LayoutRect,
) -> Rectangle<i32, Logical> {
    if outer.size.0 <= 0 || outer.size.1 <= 0 {
        return bounds;
    }
    let scale = f64::from(geometry.size.0) / f64::from(outer.size.0);
    let map = |value: i32, from: i32, to: i32| {
        (f64::from(to) + f64::from(value - from) * scale).round() as i32
    };
    let size = |value: i32| (f64::from(value) * scale).round() as i32;
    Rectangle::new(
        (
            map(bounds.loc.x, outer.location.0, geometry.location.0),
            map(bounds.loc.y, outer.location.1, geometry.location.1),
        )
            .into(),
        (size(bounds.size.w), size(bounds.size.h)).into(),
    )
}

#[derive(Default)]
pub(super) struct ClosingRenderCache {
    active: HashMap<(ImageId, TransitionGeneration), String>,
    live: HashSet<(ImageId, TransitionGeneration)>,
    objects: HashMap<(ImageId, TransitionGeneration), CachedCloseObject>,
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
        snapshots: &ViewImageCache,
        close: &SceneCloseFade,
        output: SceneOutput<'_>,
        white: &MemoryRenderBuffer,
    ) -> Option<Vec<SceneRenderElement>> {
        if close.effect == sweets_config::WindowAnimationType::Fade {
            return snapshots.render(renderer, close.image, close.alpha, &output.into(), white);
        }

        let key = (close.image, close.generation);
        self.live.insert(key);
        self.active.insert(key, close.output_name.clone());
        match self.render_transform(renderer, snapshots, close, output, white) {
            Ok(element) => Some(vec![element]),
            Err(error) => {
                warn!(
                    image = ?close.image,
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
        snapshots: &ViewImageCache,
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
        let key = (close.image, close.generation);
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
                .render(renderer, close.image, 1.0, &output.into(), white)
                .ok_or(CloseRenderError::MissingSnapshot)?;
            if elements.is_empty() {
                return Err(CloseRenderError::MissingSnapshot);
            }
            let outer = Rectangle::new(close.outer.location.into(), close.outer.size.into());
            let physical_outer =
                physical_rect_from_rounded_edges(outer, output.geometry, output.scale);
            // Composite over whatever the image needs, not over the rectangle
            // the shell froze. The two normally agree, but the snapshot is
            // whatever the last render produced and the frozen rectangle is
            // current shell state, so they can differ by a frame - and
            // compositing over the smaller one silently clips whichever side
            // falls outside, the border first. `bounds` is carried so the
            // whole-object mapping below moves the same rectangle.
            let bounds = elements.iter().fold(physical_outer, |bounds, element| {
                use smithay::backend::renderer::element::Element;
                bounds.merge(element.geometry(output.scale.into()))
            });
            let (texture, _sync) =
                render_snapshot_elements(renderer, bounds, output.scale, &elements)
                    .map_err(CloseRenderError::Composition)?;
            self.objects.insert(
                key,
                CachedCloseObject {
                    qualification,
                    texture,
                    bounds: logical_bounds(bounds, output.geometry, output.scale),
                },
            );
        }
        let (texture, bounds) = self
            .objects
            .get(&key)
            .map(|cached| (cached.texture.clone(), cached.bounds))
            .ok_or(CloseRenderError::MissingSnapshot)?;
        resize_texture_element(
            renderer,
            texture,
            transformed_bounds(bounds, close.outer, close.geometry_outer),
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
    active: &HashMap<(ImageId, TransitionGeneration), String>,
    live: &HashSet<(ImageId, TransitionGeneration)>,
    output_name: &str,
) -> Vec<(ImageId, TransitionGeneration)> {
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

    use crate::{animation::TransitionGeneration, desktop::ViewId, shell::ImageId};

    use super::retired_close_objects;

    #[test]
    fn detached_close_objects_retire_only_after_their_own_output_frame() {
        let first = (
            ImageId::View(ViewId::for_test(1)),
            TransitionGeneration::FIRST,
        );
        let second = (
            ImageId::View(ViewId::for_test(2)),
            TransitionGeneration::FIRST.next(),
        );
        let other_output = (
            ImageId::View(ViewId::for_test(3)),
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
