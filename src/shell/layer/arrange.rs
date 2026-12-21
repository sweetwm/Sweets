use std::sync::MutexGuard;

use smithay::{
    desktop::{LayerMap, LayerSurface, layer_map_for_output},
    output::Output,
    utils::{Logical, Rectangle},
};

use super::LayerScene;
use crate::layout::LayoutRect;

impl LayerScene {
    pub(crate) fn work_areas(&self, outputs: &[Output]) -> Vec<(String, LayoutRect)> {
        outputs
            .iter()
            .map(|output| {
                let zone = layer_map(output).non_exclusive_zone();
                let location = output.current_location() + zone.loc;
                (
                    output.name(),
                    LayoutRect::new((location.x, location.y), (zone.size.w, zone.size.h)),
                )
            })
            .collect()
    }

    pub(super) fn map_record(&mut self, index: usize) -> Result<(), String> {
        if self.records[index].in_map {
            return Ok(());
        }
        let Some(output) = self.records[index].resolved_output.clone() else {
            return Ok(());
        };
        update_layer_map(&output, |map| map.map_layer(&self.records[index].surface))
            .map_err(|error| error.to_string())?;
        // Smithay stacks each new map above the surfaces already in its layer map
        self.map_order = self.map_order.saturating_add(1);
        self.records[index].map_order = self.map_order;
        self.records[index].in_map = true;
        Ok(())
    }

    pub(super) fn unmap_record(&mut self, index: usize) {
        if !self.records[index].in_map {
            self.records[index].geometry = None;
            return;
        }
        let output = self.records[index].resolved_output.clone();
        if let Some(output) = &output {
            unmap_layer(output, &self.records[index].surface);
        }
        self.records[index].in_map = false;
        self.records[index].geometry = None;
        if let Some(output) = output {
            self.refresh_output_geometry(&output);
        }
    }

    pub(super) fn arrange_output(&mut self, output: &Output) {
        update_layer_map(output, LayerMap::arrange);
        self.refresh_output_geometry(output);
    }

    pub(super) fn refresh_output_geometry(&mut self, output: &Output) {
        let geometries = {
            let map = layer_map(output);
            self.records
                .iter()
                .filter(|record| record.in_map && record.resolved_output.as_ref() == Some(output))
                .map(|record| {
                    (
                        record.id,
                        map.layer_geometry(&record.surface)
                            .map(|geometry| geometry_to_global(output, geometry)),
                    )
                })
                .collect::<Vec<_>>()
        };
        for (id, geometry) in geometries {
            if let Some(record) = self.records.iter_mut().find(|record| record.id == id) {
                record.geometry = geometry;
            }
        }
    }
}

struct LayerLayoutOutput(Output);

fn layout_output(output: &Output) -> &Output {
    // Keep Smithay's unconditional arrange-time enters off the advertised output.
    &output
        .user_data()
        .get_or_insert_threadsafe(|| {
            LayerLayoutOutput(Output::new(output.name(), output.physical_properties()))
        })
        .0
}

pub(super) fn layer_map(output: &Output) -> MutexGuard<'_, LayerMap> {
    layer_map_for_output(layout_output(output))
}

fn update_layer_map<T>(output: &Output, update: impl FnOnce(&mut LayerMap) -> T) -> T {
    let layout = layout_output(output);
    layout.change_current_state(
        output.current_mode(),
        Some(output.current_transform()),
        Some(output.current_scale()),
        None,
    );
    let result = update(&mut layer_map_for_output(layout));
    layout.leave_all();
    result
}

pub(super) fn unmap_layer(output: &Output, surface: &LayerSurface) {
    update_layer_map(output, |map| map.unmap_layer(surface));
    surface.with_surfaces(|surface, _| output.leave(surface));
}

/// places one arranged layer rectangle in the global coordinate space
fn geometry_to_global(
    output: &Output,
    geometry: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    Rectangle::new(output.current_location() + geometry.loc, geometry.size)
}
