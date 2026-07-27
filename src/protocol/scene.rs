use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::shell::wlr_layer::Layer,
};
use tracing::debug;

use crate::shell::{KeyboardFocusChange, PointerTarget, SceneElement, SceneSurface};

use super::State;

impl State {
    pub(crate) fn scene_elements(&mut self) -> Vec<SceneElement> {
        if self.is_session_locked() {
            return self.session_lock_scene_elements();
        }
        let fullscreen_outputs = self
            .shell
            .fullscreen_output_names()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let on_fullscreen_output = |element: &SceneElement| {
            fullscreen_outputs
                .iter()
                .any(|output| output == element.output_name())
        };
        let shell = self.shell.scene_elements();
        let mut elements = layer_elements(self.layers.scene_surfaces(&[Layer::Overlay]));
        elements.extend(
            shell
                .iter()
                .filter(|element| on_fullscreen_output(element))
                .cloned(),
        );
        elements.extend(
            layer_elements(self.layers.scene_surfaces(&[Layer::Top]))
                .into_iter()
                .filter(|element| !on_fullscreen_output(element)),
        );
        elements.extend(
            shell
                .into_iter()
                .filter(|element| !on_fullscreen_output(element)),
        );
        elements.extend(
            layer_elements(
                self.layers
                    .scene_surfaces(&[Layer::Bottom, Layer::Background]),
            )
            .into_iter()
            .filter(|element| !on_fullscreen_output(element)),
        );
        elements
    }

    pub(crate) fn scene_surfaces(&self) -> Vec<SceneSurface> {
        if self.is_session_locked() {
            return self.session_lock_scene_surfaces();
        }
        let fullscreen_outputs = self.shell.fullscreen_output_names();
        let on_fullscreen_output =
            |surface: &SceneSurface| fullscreen_outputs.contains(&surface.output_name.as_str());
        let shell = self.shell.scene_surfaces();
        let mut surfaces = self.layers.scene_surfaces(&[Layer::Overlay]);
        surfaces.extend(
            shell
                .iter()
                .filter(|surface| on_fullscreen_output(surface))
                .cloned(),
        );
        surfaces.extend(
            self.layers
                .scene_surfaces(&[Layer::Top])
                .into_iter()
                .filter(|surface| !on_fullscreen_output(surface)),
        );
        surfaces.extend(
            shell
                .into_iter()
                .filter(|surface| !on_fullscreen_output(surface)),
        );
        surfaces.extend(
            self.layers
                .scene_surfaces(&[Layer::Bottom, Layer::Background])
                .into_iter()
                .filter(|surface| !on_fullscreen_output(surface)),
        );
        surfaces
    }

    pub(super) fn repair_keyboard_focus(&mut self) {
        let change = self.shell.repair_keyboard_focus();
        self.apply_keyboard_focus(change);
    }

    pub(super) fn apply_keyboard_focus(&mut self, change: Option<KeyboardFocusChange>) {
        self.update_keyboard_focus();
        self.redraw_requested |= change.is_some();
    }

    pub(super) fn surface_under(&self, point: Point<f64, Logical>) -> Option<PointerTarget> {
        if self.is_session_locked() {
            return self.session_lock_surface_under(point);
        }
        self.layers
            .surface_under(point, &[Layer::Overlay])
            .or_else(|| {
                if self.shell.fullscreen_at(point) {
                    self.shell.surface_under(point)
                } else {
                    self.layers
                        .surface_under(point, &[Layer::Top])
                        .or_else(|| self.shell.surface_under(point))
                        .or_else(|| {
                            self.layers
                                .surface_under(point, &[Layer::Bottom, Layer::Background])
                        })
                }
            })
    }

    pub(super) fn surface_is_visible(&self, surface: &WlSurface) -> bool {
        if self.is_session_locked() {
            return self
                .session_lock_scene_surfaces()
                .iter()
                .any(|lock| super::surface_state::surface_tree_contains(&lock.surface, surface));
        }
        if self.shell.surface_is_visible(surface) {
            return true;
        }
        self.layers
            .surface_layer_and_output(surface)
            .is_some_and(|(layer, output)| {
                layer == Layer::Overlay
                    || !self
                        .shell
                        .fullscreen_output_names()
                        .contains(&output.as_str())
            })
    }

    pub(super) fn surface_output_assignments(&self) -> Vec<(WlSurface, Option<String>)> {
        let mut assignments = self.shell.surface_output_assignments();
        assignments.extend(self.layers.surface_output_assignments());
        assignments.extend(self.session_lock_surface_assignments());
        assignments
    }

    pub(super) fn update_keyboard_focus(&mut self) {
        if self.is_session_locked() {
            let focus = self.session_lock_focus_surface();
            let keyboard = self.keyboard.clone();
            if keyboard.current_focus() != focus {
                debug!(
                    surface = ?focus.as_ref().map(Resource::id),
                    target = "session-lock",
                    "updated keyboard focus"
                );
                keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
                self.redraw_requested = true;
            }
            return;
        }
        let selected_output = self.shell.selected_output_name();
        let fullscreen = selected_output
            .is_some_and(|selected| self.shell.fullscreen_output_names().contains(&selected));
        let focus = self
            .layers
            .keyboard_focus(selected_output, fullscreen)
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

fn layer_elements(surfaces: Vec<SceneSurface>) -> Vec<SceneElement> {
    surfaces.into_iter().map(SceneElement::Surface).collect()
}
