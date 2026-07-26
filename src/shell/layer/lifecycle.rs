use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{LayerSurface, layer_map_for_output},
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Rectangle},
    wayland::{
        compositor::with_states,
        shell::wlr_layer::{LayerSurface as WlrLayerSurface, LayerSurfaceData},
    },
};
use tracing::{info, trace};

use super::{LayerCommit, LayerId, LayerRecord, LayerScene};

impl LayerScene {
    pub(crate) fn add(
        &mut self,
        surface: WlrLayerSurface,
        namespace: String,
        requested_output: String,
        explicit_output: bool,
        resolved_output: Output,
    ) -> Result<(), String> {
        let id = LayerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let layer = LayerSurface::new(surface, namespace);
        layer_map_for_output(&resolved_output)
            .map_layer(&layer)
            .map_err(|error| error.to_string())?;
        let state = layer.cached_state();
        info!(
            ?id,
            surface = ?layer.wl_surface().id(),
            namespace = layer.namespace(),
            requested_output,
            output = resolved_output.name(),
            explicit_output,
            layer = ?state.layer,
            "created layer surface"
        );
        self.records.push(LayerRecord {
            id,
            surface: layer,
            requested_output,
            explicit_output,
            resolved_output: Some(resolved_output),
            popup_roots: Vec::new(),
            mapped: false,
            layer: state.layer,
            keyboard_interactivity: state.keyboard_interactivity,
            geometry: None,
        });
        Ok(())
    }

    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) -> LayerCommit {
        let Some(index) = self.record_index_for_surface(surface) else {
            return LayerCommit::default();
        };
        if self.records[index].surface.wl_surface() != surface {
            return LayerCommit {
                redraw: self.records[index].mapped,
                ..LayerCommit::default()
            };
        }

        let previous = self.update_root_commit(index, surface);
        self.repair_on_demand_focus(index, previous.mapped);
        let record = &self.records[index];
        let membership_changed = previous.mapped != record.mapped;
        let state_changed = previous.layer != record.layer
            || previous.interactivity != record.keyboard_interactivity
            || previous.geometry != record.geometry;

        if membership_changed {
            info!(
                layer = ?record.id,
                surface = ?surface.id(),
                mapped = record.mapped,
                output = record.resolved_output.as_ref().map(Output::name),
                current_layer = ?record.layer,
                keyboard_interactivity = ?record.keyboard_interactivity,
                geometry = ?record.geometry,
                "changed layer-surface map state"
            );
        } else {
            trace!(
                layer = ?record.id,
                surface = ?surface.id(),
                mapped = record.mapped,
                "committed layer surface"
            );
        }

        LayerCommit {
            membership_changed,
            redraw: record.mapped || previous.mapped || state_changed,
        }
    }

    pub(crate) fn remove_layer(&mut self, surface: &WlrLayerSurface) -> bool {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.surface.layer_surface() == surface)
        else {
            return false;
        };
        self.remove_index(index, "destroyed layer surface");
        true
    }

    pub(crate) fn remove_surface(&mut self, surface: &WlSurface) -> bool {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.surface.wl_surface() == surface)
        else {
            self.remove_popup(surface);
            return false;
        };
        self.remove_index(index, "removed layer surface after wl_surface destruction");
        true
    }

    pub(crate) fn prune_dead(&mut self) -> bool {
        let mut removed = false;
        let mut index = 0;
        while index < self.records.len() {
            if self.records[index].surface.alive() {
                self.records[index]
                    .popup_roots
                    .retain(|surface| surface.alive());
                index += 1;
            } else {
                self.remove_index(index, "pruned disconnected layer surface");
                removed = true;
            }
        }
        removed
    }

    pub(crate) fn sync_outputs(&mut self, outputs: &[Output], selected: Option<&str>) -> bool {
        let mut changed = false;
        for record in &mut self.records {
            let desired = resolve_output(record, outputs, selected);
            if record.resolved_output == desired {
                update_geometry(record);
                continue;
            }

            if let Some(previous) = record.resolved_output.take() {
                layer_map_for_output(&previous).unmap_layer(&record.surface);
            }
            if let Some(output) = &desired
                && layer_map_for_output(output)
                    .map_layer(&record.surface)
                    .is_err()
            {
                record.surface.layer_surface().send_close();
                continue;
            }
            record.resolved_output.clone_from(&desired);
            update_geometry(record);
            info!(
                layer = ?record.id,
                requested_output = record.requested_output,
                explicit_output = record.explicit_output,
                output = desired.as_ref().map(Output::name),
                "repaired layer-surface output assignment"
            );
            changed = true;
        }
        changed || self.repair_focus_marker()
    }

    fn update_root_commit(&mut self, index: usize, surface: &WlSurface) -> PreviousState {
        let record = &mut self.records[index];
        let previous = PreviousState {
            mapped: record.mapped,
            layer: record.layer,
            interactivity: record.keyboard_interactivity,
            geometry: record.geometry,
        };
        update_geometry(record);

        if !initial_configure_sent(surface) {
            let serial = record.surface.layer_surface().send_configure();
            trace!(
                layer = ?record.id,
                surface = ?surface.id(),
                ?serial,
                geometry = ?record.geometry,
                "sent initial layer-surface configure"
            );
        }

        let state = record.surface.cached_state();
        record.layer = state.layer;
        record.keyboard_interactivity = state.keyboard_interactivity;
        record.mapped = surface_is_mapped(surface);
        previous
    }

    fn remove_index(&mut self, index: usize, message: &'static str) {
        let record = self.records.remove(index);
        if let Some(output) = &record.resolved_output {
            layer_map_for_output(output).unmap_layer(&record.surface);
        }
        if self.on_demand_focus == Some(record.id) {
            self.on_demand_focus = None;
        }
        info!(
            layer = ?record.id,
            surface = ?record.surface.wl_surface().id(),
            mapped = record.mapped,
            output = record.resolved_output.as_ref().map(Output::name),
            "{message}"
        );
    }
}

struct PreviousState {
    mapped: bool,
    layer: smithay::wayland::shell::wlr_layer::Layer,
    interactivity: smithay::wayland::shell::wlr_layer::KeyboardInteractivity,
    geometry: Option<Rectangle<i32, Logical>>,
}

fn resolve_output(
    record: &LayerRecord,
    outputs: &[Output],
    selected: Option<&str>,
) -> Option<Output> {
    outputs
        .iter()
        .find(|output| output.name() == record.requested_output)
        .or_else(|| selected.and_then(|name| outputs.iter().find(|output| output.name() == name)))
        .or_else(|| outputs.first())
        .cloned()
}

fn update_geometry(record: &mut LayerRecord) {
    let Some(output) = &record.resolved_output else {
        record.geometry = None;
        return;
    };
    let mut map = layer_map_for_output(output);
    map.arrange();
    record.geometry = map
        .layer_geometry(&record.surface)
        .map(|geometry| geometry_to_global(output, &record.surface, geometry));
}

fn geometry_to_global(
    output: &Output,
    layer: &LayerSurface,
    geometry: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(
        output.current_location() + geometry.loc,
        layer.geometry().size,
    )
}

pub(super) fn surface_is_mapped(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

fn initial_configure_sent(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states
            .data_map
            .get::<LayerSurfaceData>()
            .and_then(|data| data.lock().ok().map(|data| data.initial_configure_sent))
            .unwrap_or(false)
    })
}
