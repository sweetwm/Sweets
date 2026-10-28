use smithay::{
    backend::renderer::element::RenderElementStates,
    desktop::utils::{
        OutputPresentationFeedback, bbox_from_surface_tree,
        surface_presentation_feedback_flags_from_states, take_presentation_feedback_surface_tree,
    },
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Rectangle},
};

use super::{CursorSnapshot, geometry::output_holds_cursor};
use crate::shell::SceneElement;

pub(crate) fn take_presentation_feedback(
    output: &Output,
    elements: &[SceneElement],
    cursor: &CursorSnapshot,
    output_geometry: Rectangle<i32, Logical>,
    render_states: &RenderElementStates,
) -> OutputPresentationFeedback {
    let mut feedback = OutputPresentationFeedback::new(output);
    let output_name = output.name();
    for run in elements.iter().filter_map(|element| match element {
        SceneElement::Projected(run)
            if !run.role.is_preview() && run.output_name == output_name =>
        {
            Some(run)
        }
        _ => None,
    }) {
        for surface in run.elements.iter().filter_map(|element| match element {
            SceneElement::Surface(surface) => Some(surface),
            _ => None,
        }) {
            take_surface_feedback(&surface.surface, output, render_states, &mut feedback);
        }
    }
    for scene_surface in elements.iter().filter_map(|element| match element {
        SceneElement::Surface(surface)
            if surface.visible_on_output(&output_name, output_geometry) =>
        {
            Some(surface)
        }
        SceneElement::Resize(resize)
            if resize
                .destination
                .visible_on_output(&output_name, output_geometry) =>
        {
            Some(&resize.destination)
        }
        SceneElement::OpenFade(open)
            if open
                .destination
                .visible_on_output(&output_name, output_geometry) =>
        {
            Some(&open.destination)
        }
        SceneElement::Surface(_)
        | SceneElement::Projected(_)
        | SceneElement::Blur(_)
        | SceneElement::Border(_)
        | SceneElement::Wallpaper(_)
        | SceneElement::Solid(_)
        | SceneElement::Text(_)
        | SceneElement::Memory(_)
        | SceneElement::CloseFade(_)
        | SceneElement::OpenFade(_)
        | SceneElement::Resize(_)
        | SceneElement::Damage(_)
        | SceneElement::DimAround(_) => None,
    }) {
        take_surface_feedback(&scene_surface.surface, output, render_states, &mut feedback);
    }
    if output_holds_cursor(output_geometry, cursor.location)
        && let CursorImageStatus::Surface(surface) = &cursor.image
    {
        take_surface_feedback(surface, output, render_states, &mut feedback);
    }
    if let Some(icon) = cursor.dnd_icon.as_ref()
        && bbox_from_surface_tree(&icon.surface, icon.location.to_i32_round())
            .overlaps(output_geometry)
    {
        take_surface_feedback(&icon.surface, output, render_states, &mut feedback);
    }
    feedback
}

fn take_surface_feedback(
    surface: &WlSurface,
    output: &Output,
    render_states: &RenderElementStates,
    feedback: &mut OutputPresentationFeedback,
) {
    take_presentation_feedback_surface_tree(
        surface,
        feedback,
        |surface, _| {
            render_states
                .element_was_presented(surface)
                .then(|| output.clone())
        },
        |surface, _| surface_presentation_feedback_flags_from_states(surface, None, render_states),
    );
}
