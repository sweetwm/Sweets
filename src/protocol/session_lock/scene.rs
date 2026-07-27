use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::shell::{PointerTarget, SceneElement, SceneSurface};

use super::{SessionLock, output::LockOutput};

impl SessionLock {
    pub(super) fn scene_elements(&self) -> Vec<SceneElement> {
        if !self.is_secure() {
            return Vec::new();
        }
        self.outputs
            .iter()
            .flat_map(LockOutput::scene_elements)
            .collect()
    }

    pub(super) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        if !self.is_secure() {
            return Vec::new();
        }
        self.outputs
            .iter()
            .filter_map(LockOutput::scene_surface_element)
            .collect()
    }

    pub(super) fn surface_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
        self.outputs
            .iter()
            .filter_map(|output| {
                Some((
                    output.surface.as_ref()?.wl_surface().clone(),
                    Some(output.output.name()),
                ))
            })
            .collect()
    }

    pub(super) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        if !self.is_secure() {
            return None;
        }
        self.outputs
            .iter()
            .find_map(|output| output.surface_under(point))
    }

    pub(super) fn focus_surface(&self, point: Point<f64, Logical>) -> Option<WlSurface> {
        if !self.is_secure() {
            return None;
        }
        self.outputs
            .iter()
            .find_map(|output| output.focus_surface(point))
            .or_else(|| {
                self.outputs
                    .iter()
                    .find_map(LockOutput::mapped_surface_anywhere)
            })
    }
}
