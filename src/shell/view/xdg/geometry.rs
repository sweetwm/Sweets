use smithay::{
    backend::renderer::{buffer_dimensions, utils::RendererSurfaceStateUserData},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{
            BufferAssignment, SurfaceAttributes, TraversalAction, with_states,
            with_surface_tree_downward,
        },
        shell::xdg::SurfaceCachedState,
        viewporter::ViewportCachedState,
    },
};

pub(super) fn window_geometry(surface: &WlSurface) -> Rectangle<i32, Logical> {
    let bounding_box = surface_tree_bbox(surface);
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceCachedState>()
            .current()
            .geometry
            .and_then(|geometry| geometry.intersection(bounding_box))
    })
    .unwrap_or(bounding_box)
}

pub(super) fn pending_window_size(surface: &WlSurface) -> Option<(i32, i32)> {
    with_states(surface, |states| {
        let surface_size = {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let attributes = attributes.pending();
            let Some(BufferAssignment::NewBuffer(buffer)) = attributes.buffer.as_ref() else {
                return None;
            };
            let buffer_size = buffer_dimensions(buffer)?;
            let viewport_size = {
                let mut viewport = states.cached_state.get::<ViewportCachedState>();
                viewport.pending().size()
            };
            viewport_size.unwrap_or_else(|| {
                buffer_size.to_logical(attributes.buffer_scale, attributes.buffer_transform.into())
            })
        };
        let geometry = {
            let mut state = states.cached_state.get::<SurfaceCachedState>();
            state.pending().geometry
        };
        let size = geometry
            .map(|geometry| geometry.size)
            .unwrap_or(surface_size);
        Some((size.w.min(surface_size.w), size.h.min(surface_size.h)))
    })
}

fn surface_tree_bbox(surface: &WlSurface) -> Rectangle<i32, Logical> {
    let mut bounding_box = Rectangle::new((0, 0).into(), (0, 0).into());
    with_surface_tree_downward(
        surface,
        (0, 0).into(),
        |_, states, location: &Point<i32, Logical>| {
            let Some(view) = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|data| data.lock().ok()?.view())
            else {
                return TraversalAction::SkipChildren;
            };

            let location = *location + view.offset;
            bounding_box = bounding_box.merge(Rectangle::new(location, view.dst));
            TraversalAction::DoChildren(location)
        },
        |_, _, _| {},
        |_, _, _| true,
    );
    bounding_box
}
