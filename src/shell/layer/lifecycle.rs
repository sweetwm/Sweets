use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::LayerSurface,
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Rectangle},
    wayland::{
        compositor::with_states,
        shell::wlr_layer::{
            KeyboardInteractivity, LayerSurface as WlrLayerSurface, LayerSurfaceData,
        },
    },
};
use tracing::{info, trace};

use super::{LayerCommit, LayerId, LayerRecord, LayerScene, arrange::unmap_layer, config_layer};

impl LayerScene {
    pub(crate) fn add(
        &mut self,
        surface: WlrLayerSurface,
        namespace: String,
        requested_output: String,
        explicit_output: bool,
        resolved_output: Output,
    ) {
        let id = LayerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let layer = LayerSurface::new(surface, namespace);
        let state = layer.cached_state();
        let identity = sweets_config::LayerIdentity::new(
            layer.namespace().to_owned(),
            config_layer(state.layer),
        );
        let appearance = sweets_config::resolve_layer_appearance(&self.rules, &identity);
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
            in_map: false,
            map_order: 0,
            mapped: false,
            layer: state.layer,
            keyboard_interactivity: state.keyboard_interactivity,
            anchor: state.anchor,
            geometry: None,
            identity,
            appearance,
            appearance_epoch: 0,
            blur_id: smithay::backend::renderer::element::Id::new(),
            block_out_id: smithay::backend::renderer::element::Id::new(),
            blur_commit: Default::default(),
            blur_parameters: None,
            shadow_id: smithay::backend::renderer::element::Id::new(),
            shadow_commit: Default::default(),
            shadow_parameters: None,
            open: None,
            presented_blur: None,
            presented_shadow: None,
            presented_dim: None,
        });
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
        // an open transition draws from the live surface tree, so an unmap
        // leaves it nothing to draw
        if previous.mapped && !self.records[index].mapped {
            self.records[index].open = None;
        }
        self.repair_on_demand_focus(index, previous.mapped);
        let record = &self.records[index];
        let state = record.surface.cached_state();
        let membership_changed = previous.mapped != record.mapped;
        let state_changed = previous.layer != record.layer
            || previous.interactivity != record.keyboard_interactivity
            || previous.geometry != record.geometry
            || previous.appearance != record.appearance;

        if membership_changed {
            info!(
                layer = ?record.id,
                surface = ?surface.id(),
                mapped = record.mapped,
                output = record.resolved_output.as_ref().map(Output::name),
                current_layer = ?record.layer,
                keyboard_interactivity = ?record.keyboard_interactivity,
                anchor = ?state.anchor,
                exclusive_zone = ?state.exclusive_zone,
                exclusive_edge = ?state.exclusive_edge,
                margin = ?state.margin,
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
            arranged: true,
            membership_changed,
            redraw: record.mapped || previous.mapped || state_changed,
            root_mapped: !previous.mapped && record.mapped,
            root_unmapped: previous.mapped && !record.mapped,
            lost_keyboard_interactivity: previous.mapped
                && record.mapped
                && previous.interactivity != KeyboardInteractivity::None
                && record.keyboard_interactivity == KeyboardInteractivity::None,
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
                continue;
            }

            if record.in_map
                && let Some(previous) = record.resolved_output.take()
            {
                unmap_layer(&previous, &record.surface);
                record.in_map = false;
            }
            record.resolved_output.clone_from(&desired);
            record.geometry = None;
            // an output change invalidates both the geometry this transition is travelling through
            // and the output pacing it.
            record.open = None;
            info!(
                layer = ?record.id,
                requested_output = record.requested_output,
                explicit_output = record.explicit_output,
                output = desired.as_ref().map(Output::name),
                "repaired layer-surface output assignment"
            );
            changed = true;
        }
        for index in 0..self.records.len() {
            if !self.records[index].mapped || self.records[index].in_map {
                continue;
            }
            if self.map_record(index).is_err() {
                self.records[index].surface.layer_surface().send_close();
            }
        }
        for output in outputs {
            self.arrange_output(output);
        }
        self.retain_closes_on(outputs);
        changed || self.repair_focus_marker()
    }

    fn update_root_commit(&mut self, index: usize, surface: &WlSurface) -> PreviousState {
        let previous = PreviousState {
            mapped: self.records[index].mapped,
            layer: self.records[index].layer,
            interactivity: self.records[index].keyboard_interactivity,
            geometry: self.records[index].geometry,
            appearance: self.records[index].appearance,
        };
        let mapped = surface_is_mapped(surface);
        if !self.records[index].in_map && self.map_record(index).is_err() {
            self.records[index].surface.layer_surface().send_close();
            return previous;
        }
        if let Some(output) = self.records[index].resolved_output.clone() {
            self.arrange_output(&output);
        }

        if !previous.mapped && !initial_configure_sent(surface) {
            let serial = self.records[index].surface.layer_surface().send_configure();
            trace!(
                layer = ?self.records[index].id,
                surface = ?surface.id(),
                ?serial,
                geometry = ?self.records[index].geometry,
                "sent initial layer-surface configure"
            );
        }

        if mapped {
            let state = self.records[index].surface.cached_state();
            self.records[index].layer = state.layer;
            self.records[index]
                .identity
                .set_layer(config_layer(state.layer));
            self.resolve_record_appearance(index);
            self.records[index].keyboard_interactivity = state.keyboard_interactivity;
            self.records[index].anchor = state.anchor;
        }
        // before `mapped` moves and before `unmap_record` clears the geometry
        // the close has to freeze at.
        if !mapped && self.records[index].mapped {
            self.stage_close(index, previous.geometry);
        }
        self.records[index].mapped = mapped;
        if !mapped {
            self.unmap_record(index);
        }
        previous
    }

    fn remove_index(&mut self, index: usize, message: &'static str) {
        self.stage_close(index, self.records[index].geometry);
        let record = self.records.remove(index);
        let output = record.resolved_output.clone();
        if record.in_map
            && let Some(output) = &output
        {
            unmap_layer(output, &record.surface);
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
        if let Some(output) = output {
            self.refresh_output_geometry(&output);
        }
    }
}

struct PreviousState {
    mapped: bool,
    layer: smithay::wayland::shell::wlr_layer::Layer,
    interactivity: smithay::wayland::shell::wlr_layer::KeyboardInteractivity,
    geometry: Option<Rectangle<i32, Logical>>,
    appearance: sweets_config::LayerAppearance,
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
