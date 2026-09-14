use smithay::{
    backend::renderer::{buffer_dimensions, utils::with_renderer_surface_state},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::{BufferAssignment, SurfaceAttributes, with_states},
        viewporter::ViewportCachedState,
    },
};

use crate::protocol::surface_client_scale;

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
        let buffer_size =
            buffer_size.to_logical(attributes.buffer_scale, attributes.buffer_transform.into());
        // smithay converts viewport destinations to compositor-logical units at the
        // request boundary. Without one, the buffer still carries the client's
        // coordinate scale and must follow the renderer's fallback conversion.
        let size = pending_logical_size(buffer_size, viewport_size, surface_client_scale(surface));
        Some((size.w, size.h))
    })
}

fn pending_logical_size(
    buffer_size: smithay::utils::Size<i32, Logical>,
    viewport_size: Option<smithay::utils::Size<i32, Logical>>,
    client_scale: f64,
) -> smithay::utils::Size<i32, Logical> {
    viewport_size.unwrap_or_else(|| apply_client_scale(buffer_size, client_scale))
}

fn apply_client_scale(
    size: smithay::utils::Size<i32, Logical>,
    client_scale: f64,
) -> smithay::utils::Size<i32, Logical> {
    if client_scale == 1.0 {
        return size;
    }
    (
        (f64::from(size.w) / client_scale).round() as i32,
        (f64::from(size.h) / client_scale).round() as i32,
    )
        .into()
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

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Size};

    use crate::shell::view::fence::content_covers;

    use super::pending_logical_size;

    #[test]
    fn xwayland_pending_buffer_evidence_uses_compositor_logical_size() {
        let client_size = Size::<i32, Logical>::from((1_544, 1_038));
        let logical_size = pending_logical_size(client_size, None, 1.5);

        assert_eq!(logical_size, Size::from((1_029, 692)));
        assert!(!content_covers(
            (1_100, 700),
            Some((logical_size.w, logical_size.h))
        ));
    }

    #[test]
    fn native_pending_buffer_evidence_keeps_its_logical_size() {
        let size = Size::<i32, Logical>::from((800, 600));
        assert_eq!(pending_logical_size(size, None, 1.0), size);
    }

    #[test]
    fn pending_viewport_size_is_already_client_scale_adjusted() {
        let buffer_size = Size::<i32, Logical>::from((1_544, 1_038));
        let viewport_size = Size::from((1_029, 692));

        assert_eq!(
            pending_logical_size(buffer_size, Some(viewport_size), 1.5),
            viewport_size
        );
    }
}
