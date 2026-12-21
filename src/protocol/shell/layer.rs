use smithay::{
    output::Output,
    reexports::wayland_server::{
        Resource,
        protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    },
    wayland::shell::{
        wlr_layer::{Layer, LayerSurface, WlrLayerShellHandler, WlrLayerShellState},
        xdg::PopupSurface,
    },
};
use tracing::{debug, warn};

use super::State;
use crate::shell::LayerAnimationRefusal;

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell
    }

    fn new_layer_surface(
        &mut self,
        surface: LayerSurface,
        output_resource: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let requested = output_resource
            .as_ref()
            .and_then(Output::from_resource)
            .map(|output| output.name());
        let explicit_output = requested.is_some();
        let selected = self.shell.selected_output_name().map(str::to_owned);
        let requested_output = requested.or(selected);
        let resolved = requested_output
            .as_deref()
            .and_then(|name| {
                self.outputs
                    .iter()
                    .find(|entry| entry.output.name() == name)
            })
            .or_else(|| self.outputs.first())
            .map(|entry| entry.output.clone());
        let (Some(requested_output), Some(resolved)) = (requested_output, resolved) else {
            warn!(
                surface = ?surface.wl_surface().id(),
                "closed layer surface because no output is active"
            );
            surface.send_close();
            return;
        };

        self.layers.add(
            surface.clone(),
            namespace,
            requested_output,
            explicit_output,
            resolved,
        );
        self.sync_surface_output_membership();
        self.redraw_requested = true;
    }

    fn new_popup(&mut self, parent: LayerSurface, popup: PopupSurface) {
        self.layers.add_popup(&parent, &popup);
        if let Some(constraint) = self.layers.popup_constraint(&popup) {
            self.shell.apply_popup_constraint(&popup, constraint);
        }
        if let Some(output) = self.output_for_surface(parent.wl_surface()) {
            crate::protocol::surface::state::sync_surface_tree_state(popup.wl_surface(), &output);
        }
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        let was_visible = self.layers.surface_is_visible(surface.wl_surface());
        self.dismiss_popups_for_root(surface.wl_surface());
        if self.layers.remove_layer(&surface) {
            self.leave_surface_outputs(surface.wl_surface());
            let work_area_changed = self.sync_layer_work_areas();
            self.arm_layer_close_animations(work_area_changed);
            self.reconfigure_layer_popups();
            self.repair_keyboard_focus();
            self.repair_pointer();
            self.redraw_requested |= was_visible;
        }
    }
}

impl State {
    pub(in crate::protocol) fn layer_work_areas(&self) -> Vec<(String, crate::layout::LayoutRect)> {
        let outputs = self
            .outputs
            .iter()
            .map(|entry| entry.output.clone())
            .collect::<Vec<_>>();
        self.layers.work_areas(&outputs)
    }

    /// admits one freshly mapped layer surface to an open animation
    pub(in crate::protocol) fn consider_layer_open_animation(
        &mut self,
        surface: &WlSurface,
        work_area_changed: bool,
    ) {
        let animations = self.shell.animations();
        let spec = animations.layer_open();
        let declined = if !animations.enabled() {
            Some("animations are disabled")
        } else if !spec.enabled() || spec.duration().is_zero() {
            Some("layer_open is disabled or has a zero duration")
        } else if work_area_changed {
            Some("the map changed the work area, so windows reflowed with it")
        } else if self.is_session_locked() {
            Some("the session is locked")
        } else {
            self.layers
                .open_animation_refusal(surface)
                .map(LayerAnimationRefusal::reason)
        };
        if let Some(reason) = declined {
            debug!(
                surface = ?surface.id(),
                reason,
                "declined a layer open animation"
            );
            return;
        }
        let generation = self.shell.next_generation();
        self.redraw_requested |= self.layers.begin_open_transition(surface, generation, spec);
    }

    /// arms every close the layer scene staged this turn
    pub(in crate::protocol) fn arm_layer_close_animations(&mut self, work_area_changed: bool) {
        let declined = if work_area_changed {
            Some("the unmap changed the work area, so windows reflowed with it")
        } else if self.is_session_locked() {
            Some("the session is locked")
        } else {
            None
        };
        while let Some(pending) = self.layers.take_pending_close() {
            if let Some(reason) = declined {
                debug!(
                    layer = ?pending.id(),
                    reason,
                    "declined a layer close animation"
                );
                continue;
            }
            let generation = self.shell.next_generation();
            self.redraw_requested |= self.layers.begin_close_transition(pending, generation);
        }
    }

    pub(in crate::protocol) fn sync_layer_work_areas(&mut self) -> bool {
        let work_areas = self.work_areas_with_error_bar(self.layer_work_areas());
        let changed = self.shell.update_work_areas(&work_areas);
        if changed {
            debug!(?work_areas, "updated desktop work areas");
        }
        self.redraw_requested |= changed;
        changed
    }

    pub(in crate::protocol) fn reconfigure_layer_popups(&mut self) {
        let constraints = self.layers.popup_constraints();
        for (popup, constraint) in constraints {
            self.shell.apply_popup_constraint(&popup, constraint);
        }
    }
}
