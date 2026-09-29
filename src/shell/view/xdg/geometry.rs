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
    let (surface_size, geometry) = with_states(surface, |states| {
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
        Some((surface_size, geometry))
    })?;
    let root = Rectangle::from_size(surface_size);
    let tree = pending_surface_tree_bbox(surface, root);
    covered_window_size(geometry, tree)
}

fn covered_window_size(
    geometry: Option<Rectangle<i32, Logical>>,
    tree: Rectangle<i32, Logical>,
) -> Option<(i32, i32)> {
    let covered = geometry.unwrap_or(tree).intersection(tree)?;
    Some((covered.size.w, covered.size.h))
}

/// The root's new buffer and the already committed descendants form the next
/// drawable extent. A client-side title bar may sit above the root buffer.
fn pending_surface_tree_bbox(
    surface: &WlSurface,
    pending_root: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let mut bounding_box = pending_root;
    with_surface_tree_downward(
        surface,
        (0, 0).into(),
        |node, states, location: &Point<i32, Logical>| {
            if node == surface {
                return TraversalAction::DoChildren(*location);
            }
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

#[cfg(test)]
mod tests {
    use smithay::utils::{Logical, Rectangle};

    use super::covered_window_size;

    #[test]
    fn decorated_tree_covers_negative_origin_window_geometry() {
        let geometry = Rectangle::<i32, Logical>::new((0, -26).into(), (829, 932).into());
        let root = Rectangle::<i32, Logical>::new((0, 0).into(), (829, 906).into());
        let titlebar = Rectangle::<i32, Logical>::new((-5, -31).into(), (840, 31).into());

        assert_eq!(covered_window_size(Some(geometry), root), Some((829, 906)));
        assert_eq!(
            covered_window_size(Some(geometry), root.merge(titlebar)),
            Some((829, 932))
        );
    }

    #[test]
    fn inset_geometry_cannot_claim_pixels_beyond_the_tree() {
        let geometry = Rectangle::<i32, Logical>::new((20, 20).into(), (800, 600).into());
        let tree = Rectangle::<i32, Logical>::new((0, 0).into(), (810, 610).into());

        assert_eq!(covered_window_size(Some(geometry), tree), Some((790, 590)));
    }
}
