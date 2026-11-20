use std::collections::{HashMap, HashSet};

use smithay::{
    backend::renderer::{
        ErasedContextId, Renderer,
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
    SceneOutput, SceneRenderElement,
    animation_snapshot::{SnapshotRenderError, render_snapshot_elements},
    geometry::physical_rect_from_rounded_edges,
    resize::resize_texture_element,
    snapshot::{FrozenLayerImage, ViewImageCache},
    upload::FillPixel,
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
    content: CloseContent,
}

enum CloseContent {
    Window {
        texture: GlesTexture,
        bounds: Rectangle<i32, Logical>,
    },
    Layer(FrozenLayerImage),
}

/// `bounds` back in logical coordinates, rounded outward so nothing is lost
pub(super) fn logical_bounds(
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
/// `geometry`, so growing the composite moves its destination with it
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
    // Transformed capture images exclude the display's retained backdrops.
    objects: HashMap<(ImageId, TransitionGeneration, bool), CachedCloseObject>,
    /// shader closes already logged as drawn with the fade instead
    shader_fallbacks: HashSet<(ImageId, TransitionGeneration)>,
}

impl ClosingRenderCache {
    /// a live outgoing owner keeps its frozen object even while its curve
    /// carries it outside the output. Visibility does not end the transition
    pub(super) fn retain(&mut self, close: &SceneCloseFade) {
        self.live.insert((close.image, close.generation));
    }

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
        fill: &FillPixel,
    ) -> Option<Vec<SceneRenderElement>> {
        if close.effect == sweets_config::WindowAnimationType::Fade
            && !matches!(close.image, ImageId::Layer(_))
        {
            return snapshots.render(
                renderer,
                close.image,
                close.alpha,
                &output.into(),
                fill,
                output.target.is_capture(),
            );
        }

        let key = (close.image, close.generation);
        self.retain(close);
        self.active.insert(key, close.output_name.clone());
        let rendered = if matches!(close.image, ImageId::Layer(_)) {
            self.render_layer(renderer, snapshots, close, output, fill)
        } else {
            self.render_transform(renderer, snapshots, close, output, fill)
                .map(|element| vec![element])
        };
        match rendered {
            Ok(elements) => Some(elements),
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

    fn render_layer(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &ViewImageCache,
        close: &SceneCloseFade,
        output: SceneOutput<'_>,
        fill: &FillPixel,
    ) -> Result<Vec<SceneRenderElement>, CloseRenderError> {
        let key = (close.image, close.generation, false);
        let qualification = CloseObjectQualification {
            renderer_context: renderer.context_id().erased(),
            output_name: close.output_name.clone(),
            output_geometry: output.geometry,
            output_scale_bits: output.scale.to_bits(),
            output_transform: output.transform,
            outer: close.outer,
        };
        if self
            .objects
            .get(&key)
            .is_none_or(|cached| cached.qualification != qualification)
        {
            let image = snapshots
                .freeze_layer(renderer, close.image, &output.into(), fill)
                .map_err(CloseRenderError::Composition)?;
            self.objects.insert(
                key,
                CachedCloseObject {
                    qualification,
                    content: CloseContent::Layer(image),
                },
            );
        }
        let source = physical_rect_from_rounded_edges(
            Rectangle::new(close.outer.location.into(), close.outer.size.into()),
            output.geometry,
            output.scale,
        );
        let destination = physical_rect_from_rounded_edges(
            Rectangle::new(
                close.geometry_outer.location.into(),
                close.geometry_outer.size.into(),
            ),
            output.geometry,
            output.scale,
        );
        let Some(CachedCloseObject {
            content: CloseContent::Layer(image),
            ..
        }) = self.objects.get(&key)
        else {
            return Err(CloseRenderError::MissingSnapshot);
        };
        image
            .render(
                renderer,
                &output.into(),
                close.alpha,
                destination.loc - source.loc,
                output.target.is_capture(),
            )
            .ok_or(CloseRenderError::Mapping)
    }

    fn render_transform(
        &mut self,
        renderer: &mut GlesRenderer,
        snapshots: &ViewImageCache,
        close: &SceneCloseFade,
        output: SceneOutput<'_>,
        fill: &FillPixel,
    ) -> Result<SceneRenderElement, CloseRenderError> {
        if close.outer.size.0 <= 0
            || close.outer.size.1 <= 0
            || close.geometry_outer.size.0 <= 0
            || close.geometry_outer.size.1 <= 0
        {
            return Err(CloseRenderError::InvalidGeometry);
        }
        let capture = output.target.is_capture();
        let key = (close.image, close.generation, capture);
        let qualification = CloseObjectQualification {
            renderer_context: renderer.context_id().erased(),
            output_name: close.output_name.clone(),
            output_geometry: output.geometry,
            output_scale_bits: output.scale.to_bits(),
            output_transform: output.transform,
            outer: close.outer,
        };
        if self
            .objects
            .get(&key)
            .is_none_or(|cached| cached.qualification != qualification)
        {
            let elements = snapshots
                .render(renderer, close.image, 1.0, &output.into(), fill, capture)
                .ok_or(CloseRenderError::MissingSnapshot)?;
            if elements.is_empty() {
                return Err(CloseRenderError::MissingSnapshot);
            }
            let outer = Rectangle::new(close.outer.location.into(), close.outer.size.into());
            let physical_outer =
                physical_rect_from_rounded_edges(outer, output.geometry, output.scale);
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
                    content: CloseContent::Window {
                        texture,
                        bounds: logical_bounds(bounds, output.geometry, output.scale),
                    },
                },
            );
        }
        let (texture, bounds) = self
            .objects
            .get(&key)
            .and_then(|cached| match &cached.content {
                CloseContent::Window { texture, bounds } => Some((texture.clone(), *bounds)),
                CloseContent::Layer(_) => None,
            })
            .ok_or(CloseRenderError::MissingSnapshot)?;
        if close.effect == sweets_config::WindowAnimationType::Shader
            && let Some(program) = self.shader_program(renderer, close)
        {
            let window = Rectangle::new(close.outer.location.into(), close.outer.size.into());
            let view = match close.image {
                ImageId::View(view) => view.number(),
                _ => 0,
            };
            return super::animation_shader::element(
                renderer,
                super::animation_shader::ShaderFrame {
                    program,
                    texture,
                    texture_bounds: bounds,
                    window,
                    visibility: close.alpha,
                    direction: -1.0,
                    seed: super::animation_shader::seed(view),
                    clip: None,
                },
                output,
            )
            .ok_or(CloseRenderError::Mapping);
        }
        resize_texture_element(
            renderer,
            texture,
            transformed_bounds(bounds, close.outer, close.geometry_outer),
            close.alpha,
            sweets_config::CornerRadius::default(),
            output,
            None,
        )
        .ok_or(CloseRenderError::Mapping)
    }

    /// this renderer's `window_close` program, or `None` to draw the fade
    fn shader_program(
        &mut self,
        renderer: &GlesRenderer,
        close: &SceneCloseFade,
    ) -> Option<smithay::backend::renderer::gles::GlesTexProgram> {
        let program = super::animation_shader::window_close_program(renderer);
        if program.is_none()
            && self
                .shader_fallbacks
                .insert((close.image, close.generation))
        {
            tracing::debug!(
                image = ?close.image,
                generation = close.generation.get(),
                "shader close drawn as a fade: no window_close program on this renderer"
            );
        }
        program
    }

    pub(super) fn finish_frame(&mut self, output_name: &str) {
        let retired = retired_close_objects(&self.active, &self.live, output_name);
        for key in retired {
            self.active.remove(&key);
            self.objects.remove(&(key.0, key.1, false));
            self.objects.remove(&(key.0, key.1, true));
            self.shader_fallbacks.remove(&key);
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
