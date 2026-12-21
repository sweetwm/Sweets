use smithay::{
    desktop::utils::{bbox_from_surface_tree, output_update},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Rectangle},
    wayland::compositor::{SurfaceAttributes, with_states},
};

use crate::rendering::DndIconSnapshot;

use crate::protocol::{State, surface_state::sync_surface_tree_state};

impl State {
    pub(in crate::protocol) fn dnd_icon_snapshot(&self) -> Option<DndIconSnapshot> {
        let icon = self.dnd.icon.as_ref().filter(|icon| icon.surface.alive())?;
        Some(DndIconSnapshot {
            surface: icon.surface.clone(),
            location: self.input.pointer_location + icon.offset.to_f64(),
        })
    }

    pub(in crate::protocol) fn dnd_icon_surface(&self) -> Option<&WlSurface> {
        self.dnd
            .icon
            .as_ref()
            .map(|icon| &icon.surface)
            .filter(|surface| surface.alive())
    }

    pub(in crate::protocol) fn dnd_icon_on_output(
        &self,
        output_geometry: Rectangle<i32, Logical>,
    ) -> bool {
        self.dnd_icon_geometry()
            .is_some_and(|geometry| geometry.overlaps(output_geometry))
    }

    pub(in crate::protocol) fn handle_dnd_icon_commit(&mut self, surface: &WlSurface) -> bool {
        let Some(icon) = self.dnd.icon.as_mut() else {
            return false;
        };
        if !crate::protocol::surface_state::surface_tree_contains(&icon.surface, surface) {
            return false;
        }

        if surface == &icon.surface {
            let buffer_delta = with_states(surface, |states| {
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer_delta
                    .take()
            });
            if let Some(buffer_delta) = buffer_delta {
                icon.offset += buffer_delta;
            }
        }
        self.sync_dnd_icon_state();
        self.redraw_requested = true;
        true
    }

    pub(in crate::protocol) fn forget_dnd_icon_surface(&mut self, surface: &WlSurface) {
        let icon_root_destroyed = self
            .dnd
            .icon
            .as_ref()
            .is_some_and(|icon| icon.surface == *surface);
        if icon_root_destroyed {
            self.clear_dnd_icon_outputs();
            self.dnd.icon = None;
            self.redraw_requested = true;
            return;
        }
        let is_icon_tree = self.dnd.icon.as_ref().is_some_and(|icon| {
            crate::protocol::surface_state::surface_tree_contains(&icon.surface, surface)
        });
        if is_icon_tree {
            self.redraw_requested = true;
        }
    }

    pub(in crate::protocol) fn sync_dnd_icon_state(&self) {
        let Some(icon) = self.dnd.icon.as_ref().filter(|icon| icon.surface.alive()) else {
            return;
        };
        let surface_position = (self.input.pointer_location + icon.offset.to_f64()).to_i32_round();
        let icon_geometry = bbox_from_surface_tree(&icon.surface, surface_position);
        let mut preferred = None;

        for output in &self.outputs {
            let output_geometry = Rectangle::new(output.output.current_location(), output.size);
            if let Some(mut overlap) = output_geometry.intersection(icon_geometry) {
                overlap.loc -= surface_position;
                output_update(&output.output, Some(overlap), &icon.surface);
                let area = i64::from(overlap.size.w) * i64::from(overlap.size.h);
                let scale = output.output.current_scale().fractional_scale();
                if preferred
                    .as_ref()
                    .is_none_or(|(preferred_scale, preferred_area, _)| {
                        scale > *preferred_scale
                            || (scale == *preferred_scale && area > *preferred_area)
                    })
                {
                    preferred = Some((scale, area, output.output.clone()));
                }
            } else {
                output_update(&output.output, None, &icon.surface);
            }
        }
        if let Some((_, _, output)) = preferred {
            sync_surface_tree_state(&icon.surface, &output);
        }
    }

    pub(in crate::protocol) fn clear_dnd_icon_outputs(&self) {
        let Some(surface) = self.dnd.icon.as_ref().map(|icon| &icon.surface) else {
            return;
        };
        for output in &self.outputs {
            output_update(&output.output, None, surface);
        }
    }

    fn dnd_icon_geometry(&self) -> Option<Rectangle<i32, Logical>> {
        let icon = self.dnd.icon.as_ref().filter(|icon| icon.surface.alive())?;
        let location = (self.input.pointer_location + icon.offset.to_f64()).to_i32_round();
        Some(bbox_from_surface_tree(&icon.surface, location))
    }
}
