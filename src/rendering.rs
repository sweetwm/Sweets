use smithay::{
    backend::renderer::{
        Color32F,
        element::{
            Kind, render_elements,
            solid::{SolidColorBuffer, SolidColorRenderElement},
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            utils::CropRenderElement,
        },
        gles::GlesRenderer,
    },
    desktop::utils::{OutputPresentationFeedback, take_presentation_feedback_surface_tree},
    input::pointer::{CursorImageStatus, CursorImageSurfaceData},
    output::Output,
    reexports::{
        wayland_protocols::wp::presentation_time::server::wp_presentation_feedback,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Logical, Point, Rectangle, Size},
    wayland::compositor::with_states,
};

use crate::shell::SceneElement;

mod capture;

pub(crate) use capture::{CaptureRenderContext, CaptureRenderError, render_capture};

const CURSOR_OUTLINE_SIZE: (i32, i32) = (14, 20);
const CURSOR_FILL_SIZE: (i32, i32) = (10, 16);
const CURSOR_FILL_OFFSET: (i32, i32) = (2, 2);

render_elements! {
    pub(crate) SceneRenderElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    ClippedSurface=CropRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>,
    Solid=SolidColorRenderElement,
}

#[derive(Clone)]
pub(crate) struct CursorSnapshot {
    pub(crate) location: Point<f64, Logical>,
    pub(crate) image: CursorImageStatus,
}

pub(crate) struct CursorRenderer {
    outline: SolidColorBuffer,
    fill: SolidColorBuffer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RenderTarget {
    Display,
    Capture { include_cursor: bool },
}

pub(crate) struct SceneOutput<'a> {
    pub(crate) geometry: Rectangle<i32, Logical>,
    pub(crate) name: &'a str,
    pub(crate) scale: f64,
    pub(crate) target: RenderTarget,
}

impl RenderTarget {
    fn includes_cursor(self) -> bool {
        matches!(
            self,
            Self::Display
                | Self::Capture {
                    include_cursor: true
                }
        )
    }
}

impl CursorRenderer {
    pub(crate) fn new() -> Self {
        Self {
            outline: SolidColorBuffer::new(CURSOR_OUTLINE_SIZE, Color32F::BLACK),
            fill: SolidColorBuffer::new(CURSOR_FILL_SIZE, [1.0, 1.0, 1.0, 1.0]),
        }
    }

    pub(crate) fn scene_elements(
        &self,
        renderer: &mut GlesRenderer,
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        output: SceneOutput<'_>,
    ) -> Vec<SceneRenderElement> {
        let mut elements = if output.target.includes_cursor() {
            self.cursor_elements(renderer, cursor, output.geometry, output.scale)
        } else {
            Vec::new()
        };
        elements.extend(scene.iter().flat_map(|element| {
            if element.output_name() != output.name {
                return Vec::new().into_iter();
            }
            if let SceneElement::Border(border) = element {
                return vec![
                    SolidColorRenderElement::from_buffer(
                        &border.buffer,
                        (border.location - output.geometry.loc)
                            .to_physical_precise_round(output.scale),
                        output.scale,
                        1.0,
                        Kind::Unspecified,
                    )
                    .into(),
                ]
                .into_iter();
            }
            if let SceneElement::Solid(solid) = element {
                return vec![
                    SolidColorRenderElement::from_buffer(
                        &solid.buffer,
                        (solid.location - output.geometry.loc)
                            .to_physical_precise_round(output.scale),
                        output.scale,
                        1.0,
                        Kind::Unspecified,
                    )
                    .into(),
                ]
                .into_iter();
            }
            let SceneElement::Surface(surface) = element else {
                unreachable!();
            };
            let location = surface.location - output.geometry.loc;
            let clip = surface
                .clip
                .unwrap_or(output.geometry)
                .intersection(output.geometry);
            let Some(clip) = clip else {
                return Vec::new().into_iter();
            };
            let local_clip = Rectangle::new(clip.loc - output.geometry.loc, clip.size)
                .to_physical_precise_round(output.scale);
            render_elements_from_surface_tree::<
                GlesRenderer,
                WaylandSurfaceRenderElement<GlesRenderer>,
            >(
                renderer,
                &surface.surface,
                location.to_physical_precise_round(output.scale),
                output.scale,
                1.0,
                Kind::Unspecified,
            )
            .into_iter()
            .filter_map(move |element| {
                CropRenderElement::from_element(element, output.scale, local_clip)
            })
            .map(SceneRenderElement::from)
            .collect::<Vec<_>>()
            .into_iter()
        }));
        elements
    }

    fn cursor_elements(
        &self,
        renderer: &mut GlesRenderer,
        cursor: &CursorSnapshot,
        output_geometry: Rectangle<i32, Logical>,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        if !output_geometry.contains(cursor.location.to_i32_round()) {
            return Vec::new();
        }

        let local = cursor.location - output_geometry.loc.to_f64();
        match &cursor.image {
            CursorImageStatus::Hidden => Vec::new(),
            CursorImageStatus::Surface(surface) if surface.alive() => {
                let hotspot = cursor_surface_hotspot(surface);
                let location: Point<i32, Logical> = (local - hotspot.to_f64()).to_i32_round();
                render_elements_from_surface_tree::<
                    GlesRenderer,
                    WaylandSurfaceRenderElement<GlesRenderer>,
                >(
                    renderer,
                    surface,
                    location.to_physical_precise_round(output_scale),
                    output_scale,
                    1.0,
                    Kind::Cursor,
                )
                .into_iter()
                .map(SceneRenderElement::from)
                .collect()
            }
            CursorImageStatus::Surface(_) | CursorImageStatus::Named(_) => {
                self.fallback_elements(local.to_i32_round(), output_scale)
            }
        }
    }

    fn fallback_elements(
        &self,
        location: Point<i32, Logical>,
        output_scale: f64,
    ) -> Vec<SceneRenderElement> {
        let fill_location = location + Point::from(CURSOR_FILL_OFFSET);
        vec![
            SolidColorRenderElement::from_buffer(
                &self.fill,
                fill_location.to_physical_precise_round(output_scale),
                output_scale,
                1.0,
                Kind::Cursor,
            )
            .into(),
            SolidColorRenderElement::from_buffer(
                &self.outline,
                location.to_physical_precise_round(output_scale),
                output_scale,
                1.0,
                Kind::Cursor,
            )
            .into(),
        ]
    }
}

fn cursor_surface_hotspot(surface: &WlSurface) -> Point<i32, Logical> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .and_then(|data| data.lock().ok().map(|attributes| attributes.hotspot))
            .unwrap_or_default()
    })
}

pub(crate) fn output_geometry(
    location: Point<i32, Logical>,
    size: Size<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(location, size)
}

pub(crate) fn take_presentation_feedback(
    output: &Output,
    elements: &[SceneElement],
    cursor: &CursorSnapshot,
    output_geometry: Rectangle<i32, Logical>,
) -> OutputPresentationFeedback {
    let mut feedback = OutputPresentationFeedback::new(output);
    for scene_surface in elements.iter().filter_map(|element| match element {
        SceneElement::Surface(surface) if surface.output_name == output.name() => Some(surface),
        SceneElement::Surface(_) | SceneElement::Border(_) | SceneElement::Solid(_) => None,
    }) {
        take_surface_feedback(&scene_surface.surface, output, &mut feedback);
    }
    if output_geometry.to_f64().contains(cursor.location)
        && let CursorImageStatus::Surface(surface) = &cursor.image
    {
        take_surface_feedback(surface, output, &mut feedback);
    }
    feedback
}

fn take_surface_feedback(
    surface: &WlSurface,
    output: &Output,
    feedback: &mut OutputPresentationFeedback,
) {
    take_presentation_feedback_surface_tree(
        surface,
        feedback,
        |_, _| Some(output.clone()),
        |_, _| wp_presentation_feedback::Kind::empty(),
    );
}
