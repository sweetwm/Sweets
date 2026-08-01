use smithay::{
    backend::renderer::{buffer_dimensions, utils::with_renderer_surface_state},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{BufferAssignment, SurfaceAttributes, with_states},
        viewporter::ViewportCachedState,
    },
};

pub(super) fn pending_surface_size(surface: &WlSurface) -> Option<(i32, i32)> {
    with_states(surface, |states| {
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
        let size = viewport_size.unwrap_or_else(|| {
            buffer_size.to_logical(attributes.buffer_scale, attributes.buffer_transform.into())
        });
        Some((size.w, size.h))
    })
}

pub(in crate::shell) fn committed_surface_geometry(surface: &WlSurface) -> Rectangle<i32, Logical> {
    with_renderer_surface_state(surface, |state| {
        state
            .view()
            .map(|view| Rectangle::new(view.offset, view.dst))
    })
    .flatten()
    .unwrap_or_else(|| Rectangle::new(Point::from((0, 0)), (0, 0).into()))
}
