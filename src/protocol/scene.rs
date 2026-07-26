use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::shell::wlr_layer::Layer,
};
use tracing::debug;

use crate::shell::{KeyboardFocusChange, PointerTarget, SceneSurface};

use super::State;

impl State {
    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        let mut surfaces = self.layers.scene_surfaces(&[Layer::Overlay, Layer::Top]);
        surfaces.extend(self.shell.scene_surfaces());
        surfaces.extend(
            self.layers
                .scene_surfaces(&[Layer::Bottom, Layer::Background]),
        );
        surfaces
    }

    pub(super) fn repair_keyboard_focus(&mut self) {
        self.shell.repair_keyboard_focus();
        self.update_keyboard_focus();
    }

    pub(super) fn apply_keyboard_focus(&mut self, _change: Option<KeyboardFocusChange>) {
        self.update_keyboard_focus();
    }

    pub(super) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        self.layers
            .surface_under(point, &[Layer::Overlay, Layer::Top])
            .or_else(|| self.shell.surface_under(point))
            .or_else(|| {
                self.layers
                    .surface_under(point, &[Layer::Bottom, Layer::Background])
            })
    }

    pub(super) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        self.layers.surface_is_visible(surface) || self.shell.surface_is_visible(surface)
    }

    pub(super) fn surface_output_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
        let mut assignments = self.shell.surface_output_assignments();
        assignments.extend(self.layers.surface_output_assignments());
        assignments
    }

    fn update_keyboard_focus(&mut self) {
        let selected_output = self.shell.selected_output_name();
        let focus = self
            .layers
            .keyboard_focus(selected_output)
            .or_else(|| self.shell.keyboard_focus_surface());
        let keyboard = self.keyboard.clone();
        if keyboard.current_focus() == focus {
            return;
        }
        let target = focus.as_ref().map(|surface| {
            if self.layers.is_layer_root(surface) {
                "layer"
            } else {
                "xdg"
            }
        });
        debug!(
            surface = ?focus.as_ref().map(Resource::id),
            ?target,
            "updated keyboard focus"
        );
        keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        self.redraw_requested = true;
        self.sync_foreign_toplevel_protocol();
    }
}
