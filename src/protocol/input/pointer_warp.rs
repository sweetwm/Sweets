use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    input::pointer::PointerHandle,
    reexports::wayland_server::{
        Resource,
        protocol::{wl_pointer::WlPointer, wl_surface::WlSurface},
    },
    utils::{Clock, Logical, Monotonic, Point, Rectangle, Serial},
    wayland::pointer_warp::PointerWarpHandler,
};
use tracing::debug;

use super::{State, pointer::PointerRelocation};

impl PointerWarpHandler for State {
    fn warp_pointer(
        &mut self,
        surface: WlSurface,
        raw_pointer: WlPointer,
        position: Point<f64, Logical>,
        serial: Serial,
    ) {
        if self.is_session_locked() {
            debug!(surface = ?surface.id(), "denied pointer warp while session is locked");
            return;
        }
        let pointer = self.pointer();
        if PointerHandle::from_resource(&raw_pointer) != Some(pointer.clone()) {
            debug!(surface = ?surface.id(), "denied pointer warp from another seat pointer");
            return;
        }
        if pointer
            .current_focus()
            .and_then(|focus| focus.wl_surface_owned())
            .as_ref()
            != Some(&surface)
        {
            debug!(surface = ?surface.id(), "denied pointer warp without pointer focus");
            return;
        }
        // every compositor owned pointer grab suspends ordinary interactions.
        // Smithay implicit click grab does not
        if self.pointer_interactions_suspended() {
            debug!(surface = ?surface.id(), "denied pointer warp during compositor grab");
            return;
        }
        if !self
            .input
            .recognizes_pointer_enter_serial(serial, &surface.id())
        {
            debug!(surface = ?surface.id(), ?serial, "denied pointer warp with invalid enter serial");
            return;
        }
        let surface_size =
            with_renderer_surface_state(&surface, |state| state.surface_size()).flatten();
        let Some(size) = surface_size else {
            debug!(surface = ?surface.id(), "denied pointer warp without a mapped surface");
            return;
        };
        if !position.x.is_finite()
            || !position.y.is_finite()
            || !Rectangle::<i32, Logical>::from_size(size)
                .to_f64()
                .contains(position)
        {
            debug!(surface = ?surface.id(), x = position.x, y = position.y, "denied pointer warp outside surface");
            return;
        }
        let origin = self
            .input
            .pointer_focus
            .as_ref()
            .filter(|(focused, _)| *focused == surface.id())
            .map(|(_, origin)| *origin)
            .or_else(|| {
                // an implicit click grab retains protocol focus after the
                // pointer leaves the surface. Its start data keeps that
                // surface's global origin until the grab ends
                pointer
                    .is_grabbed()
                    .then(|| pointer.grab_start_data())
                    .flatten()
                    .and_then(|start| start.focus)
                    .filter(|(focused, _)| focused.wl_surface_owned().as_ref() == Some(&surface))
                    .map(|(_, origin)| origin)
            });
        let Some(origin) = origin else {
            debug!(surface = ?surface.id(), "denied pointer warp without focus coordinates");
            return;
        };
        let destination = origin + position;
        if !self
            .output_geometries()
            .iter()
            .any(|geometry| geometry.to_f64().contains(destination))
        {
            debug!(surface = ?surface.id(), "denied pointer warp outside active outputs");
            return;
        }
        let time = Clock::<Monotonic>::new().now().as_millis();
        if self.pointer_constraint_blocks(destination, time) {
            debug!(surface = ?surface.id(), "denied pointer warp by active pointer constraint");
            return;
        }
        self.relocate_pointer(destination, time, PointerRelocation::ClientWarp);
    }
}
