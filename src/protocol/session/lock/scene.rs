use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

use crate::shell::{PointerTarget, SceneElement, SceneSurface};

use super::{SessionLock, output::LockOutput};

impl SessionLock {
    pub(in crate::protocol) fn scene_elements(&self) -> Vec<SceneElement> {
        if !self.is_secure() {
            return Vec::new();
        }
        let mut elements =
            if self.notice_armed && !self.outputs.iter().any(LockOutput::surface_mapped) {
                self.notice.scene_elements()
            } else {
                Vec::new()
            };
        elements.extend(self.outputs.iter().flat_map(LockOutput::scene_elements));
        elements
    }

    pub(in crate::protocol) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        if !self.is_secure() {
            return Vec::new();
        }
        self.outputs
            .iter()
            .filter_map(LockOutput::scene_surface_element)
            .collect()
    }

    pub(in crate::protocol) fn surface_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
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

    pub(in crate::protocol) fn surface_under(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<PointerTarget> {
        if !self.is_secure() {
            return None;
        }
        self.outputs
            .iter()
            .find_map(|output| output.surface_under(point))
    }

    pub(in crate::protocol) fn focus_surface(
        &self,
        point: Point<f64, Logical>,
    ) -> Option<WlSurface> {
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
