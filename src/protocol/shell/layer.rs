use smithay::{
    delegate_layer_shell,
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_output::WlOutput},
    wayland::shell::{
        wlr_layer::{Layer, LayerSurface, WlrLayerShellHandler, WlrLayerShellState},
        xdg::PopupSurface,
    },
};
use tracing::{debug, warn};

use super::State;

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
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        let was_visible = self.layers.surface_is_visible(surface.wl_surface());
        self.dismiss_popups_for_root(surface.wl_surface());
        if self.layers.remove_layer(&surface) {
            for output in &self.outputs {
                output.output.leave(surface.wl_surface());
            }
            self.sync_layer_work_areas();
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

    pub(in crate::protocol) fn sync_layer_work_areas(&mut self) -> bool {
        let work_areas = self.layer_work_areas();
        let changed = self.shell.update_work_areas(&work_areas);
        if changed {
            debug!(?work_areas, "updated layer-shell work areas");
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

delegate_layer_shell!(State);
