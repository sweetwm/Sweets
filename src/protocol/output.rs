use std::time::Duration;

use smithay::{
    desktop::utils::send_frames_surface_tree,
    output::Output,
    reexports::wayland_server::{DisplayHandle, backend::GlobalId},
    utils::{Logical, Rectangle, Size},
};
use tracing::info;

use super::State;
use crate::desktop::{OutputDescriptor, OutputIdentity};

pub(super) struct RegisteredOutput {
    pub(super) output: Output,
    global: GlobalId,
    pub(super) size: Size<i32, Logical>,
}

impl State {
    pub(super) fn output_name_from_resource(
        &self,
        resource: &smithay::reexports::wayland_server::protocol::wl_output::WlOutput,
    ) -> Option<String> {
        let output = Output::from_resource(resource)?;
        self.outputs
            .iter()
            .find(|registered| registered.output == output)
            .map(|registered| registered.output.name())
    }

    pub(crate) fn register_output(
        &mut self,
        display: &DisplayHandle,
        output: Output,
        size: Size<i32, Logical>,
    ) {
        self.sync_outputs(display, vec![(output, size)]);
    }

    pub(crate) fn sync_outputs(
        &mut self,
        display: &DisplayHandle,
        mut active: Vec<(Output, Size<i32, Logical>)>,
    ) {
        self.cancel_window_grab();
        active.sort_by_key(|(output, _)| output.name());
        let mut previous = std::mem::take(&mut self.outputs);
        let mut outputs = Vec::with_capacity(active.len());

        for (output, size) in active {
            let existing = previous
                .iter()
                .position(|entry| entry.output == output)
                .map(|index| previous.remove(index));
            let entry = match existing {
                Some(mut entry) => {
                    entry.size = size;
                    entry
                }
                None => {
                    let global = output.create_global::<Self>(display);
                    info!(output = output.name(), ?size, "advertised Wayland output");
                    RegisteredOutput {
                        output,
                        global,
                        size,
                    }
                }
            };
            outputs.push(entry);
        }

        for entry in previous {
            for (surface, _) in self.surface_output_assignments() {
                entry.output.leave(&surface);
            }
            display.disable_global::<Self>(entry.global.clone());
            self.retired_output_globals.push(entry.global);
            info!(output = entry.output.name(), "retired Wayland output");
        }

        self.outputs = outputs;
        self.shell.sync_output_topology(self.output_descriptors());
        let selected = self.shell.selected_output_name().map(str::to_owned);
        let outputs = self
            .outputs
            .iter()
            .map(|entry| entry.output.clone())
            .collect::<Vec<_>>();
        self.layers.sync_outputs(&outputs, selected.as_deref());
        let work_areas = self.layers.work_areas(&outputs);
        self.shell.finish_output_sync(&work_areas);
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn sync_outputs_with_workspace_rules(
        &mut self,
        display: &DisplayHandle,
        active: Vec<(Output, Size<i32, Logical>)>,
        rules: &[sweets_config::WorkspaceRule],
    ) {
        self.shell.set_workspace_rules(rules);
        self.sync_outputs(display, active);
    }

    pub(crate) fn replace_workspace_rules(
        &mut self,
        rules: &[sweets_config::WorkspaceRule],
    ) -> bool {
        if !self.shell.replace_workspace_rules(rules) {
            return false;
        }
        self.cancel_window_grab();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.redraw_requested = true;
        true
    }

    pub(crate) fn resize_output(&mut self, size: Size<i32, Logical>) {
        self.cancel_active_grabs();
        if let Some(output) = self.outputs.first_mut() {
            output.size = size;
        }
        self.shell.sync_output_topology(self.output_descriptors());
        let selected = self.shell.selected_output_name().map(str::to_owned);
        let outputs = self
            .outputs
            .iter()
            .map(|entry| entry.output.clone())
            .collect::<Vec<_>>();
        self.layers.sync_outputs(&outputs, selected.as_deref());
        let work_areas = self.layers.work_areas(&outputs);
        self.shell.finish_output_sync(&work_areas);
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn send_frame_callbacks(&self, output: &Output, time: Duration) {
        for surface in self
            .scene_surfaces()
            .into_iter()
            .filter(|surface| surface.output_name == output.name())
        {
            send_frames_surface_tree(
                &surface.surface,
                output,
                time,
                Some(Duration::ZERO),
                |_, _| Some(output.clone()),
            );
        }

        let cursor_on_output = self
            .outputs
            .iter()
            .find(|entry| entry.output == *output)
            .is_some_and(|entry| {
                Rectangle::new(entry.output.current_location(), entry.size)
                    .to_f64()
                    .contains(self.input.pointer_location)
            });
        if cursor_on_output && let Some(surface) = self.cursor_surface() {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }

    pub(super) fn sync_surface_output_membership(&self) {
        for (surface, assigned) in self.surface_output_assignments() {
            for output in &self.outputs {
                let output_name = output.output.name();
                if assigned.as_deref() == Some(output_name.as_str()) {
                    output.output.enter(&surface);
                } else {
                    output.output.leave(&surface);
                }
            }
        }
    }

    fn output_descriptors(&self) -> Vec<OutputDescriptor> {
        self.outputs
            .iter()
            .filter(|output| output.size.w > 0 && output.size.h > 0)
            .map(|output| {
                let location = output.output.current_location();
                let properties = output.output.physical_properties();
                OutputDescriptor::new(
                    OutputIdentity::new(
                        &output.output.name(),
                        &properties.make,
                        &properties.model,
                        &properties.serial_number,
                    ),
                    output.output.name(),
                    crate::layout::LayoutRect::new(
                        (location.x, location.y),
                        (output.size.w, output.size.h),
                    ),
                )
            })
            .collect()
    }
}
