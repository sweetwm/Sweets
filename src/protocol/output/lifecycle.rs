use std::time::Duration;

use smithay::{
    backend::renderer::element::{
        RenderElementStates, default_primary_scanout_output_compare, utils::select_dmabuf_feedback,
    },
    desktop::utils::{
        send_dmabuf_feedback_surface_tree, send_frames_surface_tree,
        surface_primary_scanout_output, update_surface_primary_scanout_output,
        with_surfaces_surface_tree,
    },
    output::Output,
    reexports::wayland_server::{DisplayHandle, backend::GlobalId},
    utils::{Logical, Rectangle, Size},
    wayland::dmabuf::DmabufFeedback,
};
use tracing::info;

use super::State;
use super::pointer_extensions::PointerSuspension;
use crate::desktop::{OutputDescriptor, OutputIdentity};

pub(in crate::protocol) struct RegisteredOutput {
    pub(in crate::protocol) output: Output,
    global: GlobalId,
    pub(in crate::protocol) size: Size<i32, Logical>,
}

impl State {
    pub(in crate::protocol) fn output_name_from_resource(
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
        self.suspend_pointer_interactions(PointerSuspension::Topology, 0);
        self.cancel_active_grabs();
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
            for assignment in self.surface_output_assignments() {
                entry.output.leave(&assignment.surface);
            }
            display.disable_global::<Self>(entry.global.clone());
            self.retired_output_globals.push(entry.global);
            info!(output = entry.output.name(), "retired Wayland output");
        }

        self.outputs = outputs;
        self.sync_session_lock_outputs();
        self.sync_output_power();
        self.sync_capture_outputs();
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
        self.sync_x11_output_policy();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, 0);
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
        self.suspend_pointer_interactions(PointerSuspension::Topology, 0);
        self.cancel_window_grab();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, 0);
        self.redraw_requested = true;
        true
    }

    pub(crate) fn resize_output(&mut self, size: Size<i32, Logical>) {
        self.suspend_pointer_interactions(PointerSuspension::Topology, 0);
        self.cancel_active_grabs();
        if let Some(output) = self.outputs.first_mut() {
            output.size = size;
        }
        self.sync_session_lock_outputs();
        self.sync_output_power();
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
        self.sync_x11_output_policy();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, 0);
        self.redraw_requested = true;
    }

    pub(crate) fn send_frame_callbacks(&self, output: &Output, time: Duration) {
        let output_name = output.name();
        let output_geometry = self
            .outputs
            .iter()
            .find(|entry| entry.output == *output)
            .map(|entry| Rectangle::new(entry.output.current_location(), entry.size));
        for surface in self.scene_surfaces().into_iter().filter(|surface| {
            output_geometry
                .is_some_and(|geometry| surface.visible_on_output(&output_name, geometry))
        }) {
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
        if output_geometry.is_some_and(|geometry| self.dnd_icon_on_output(geometry))
            && let Some(surface) = self.dnd_icon_surface()
        {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }

    pub(crate) fn apply_output_render_state(
        &self,
        output: &Output,
        states: &RenderElementStates,
        render_feedback: &DmabufFeedback,
        scanout_feedback: &DmabufFeedback,
    ) {
        let output_name = output.name();
        let output_geometry = self
            .outputs
            .iter()
            .find(|entry| entry.output == *output)
            .map(|entry| Rectangle::new(entry.output.current_location(), entry.size));
        for surface in self.scene_surfaces().into_iter().filter(|surface| {
            output_geometry
                .is_some_and(|geometry| surface.visible_on_output(&output_name, geometry))
        }) {
            apply_surface_render_state(
                &surface.surface,
                output,
                states,
                render_feedback,
                scanout_feedback,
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
            apply_surface_render_state(surface, output, states, render_feedback, scanout_feedback);
        }
        if output_geometry.is_some_and(|geometry| self.dnd_icon_on_output(geometry))
            && let Some(surface) = self.dnd_icon_surface()
        {
            apply_surface_render_state(surface, output, states, render_feedback, scanout_feedback);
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

fn apply_surface_render_state(
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    output: &Output,
    states: &RenderElementStates,
    render_feedback: &DmabufFeedback,
    scanout_feedback: &DmabufFeedback,
) {
    with_surfaces_surface_tree(surface, |surface, surface_data| {
        update_surface_primary_scanout_output(
            surface,
            output,
            surface_data,
            None,
            states,
            default_primary_scanout_output_compare,
        );
    });
    send_dmabuf_feedback_surface_tree(
        surface,
        output,
        surface_primary_scanout_output,
        |surface, _| select_dmabuf_feedback(surface, states, render_feedback, scanout_feedback),
    );
}
