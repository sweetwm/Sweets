use smithay::{
    desktop::{WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use super::ShellState;

pub(crate) struct PointerTarget {
    pub(crate) surface: WlSurface,
    pub(crate) location: Point<f64, Logical>,
    pub(crate) focus_surface: WlSurface,
}

impl ShellState {
    pub(crate) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        self.views
            .iter()
            .rev()
            .filter(|view| view.is_mapped())
            .find_map(|view| {
                under_from_surface_tree(view.surface(), point, (0, 0), WindowSurfaceType::ALL).map(
                    |(surface, location)| PointerTarget {
                        surface,
                        location: location.to_f64(),
                        focus_surface: view.surface().clone(),
                    },
                )
            })
    }
}
