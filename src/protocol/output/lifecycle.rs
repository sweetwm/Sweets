use smithay::{
    backend::input::InputTime,
    backend::renderer::element::{
        RenderElementStates, default_primary_scanout_output_compare, utils::select_dmabuf_feedback,
    },
    desktop::utils::{
        send_dmabuf_feedback_surface_tree, surface_primary_scanout_output,
        update_surface_primary_scanout_output, with_surfaces_surface_tree,
    },
    output::Output,
    reexports::wayland_server::{DisplayHandle, backend::GlobalId},
    utils::{Logical, Rectangle, Size},
    wayland::dmabuf::DmabufFeedback,
};
use tracing::info;

use super::State;
use super::pointer_extensions::PointerSuspension;
use crate::desktop::{MonitorOutputIdentity, OutputDescriptor, OutputIdentity};

pub(in crate::protocol) struct RegisteredOutput {
    pub(in crate::protocol) output: Output,
    global: GlobalId,
    pub(in crate::protocol) size: Size<i32, Logical>,
    pub(in crate::protocol) frame: super::frame::OutputFrameState,
}

impl State {
    pub(crate) fn set_monitor_identities(
        &mut self,
        outputs: Vec<crate::backend::output_config::ConnectedOutput>,
    ) {
        self.monitor_identities = outputs
            .into_iter()
            .map(|output| MonitorOutputIdentity {
                connector: output.name,
                make: output.identity.make,
                model: output.identity.model,
                serial: output.identity.serial,
            })
            .collect();
    }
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

    /// retains the desktop before backend output geometry changes
    pub(crate) fn capture_output_presentation(&mut self) {
        self.shell.begin_output_sync();
    }

    /// opens an output topology change
    fn begin_output_change(&mut self) {
        self.suspend_pointer_interactions(PointerSuspension::Topology, InputTime::now());
        self.cancel_active_grabs();
        let owned = self.overview_owns_input();
        self.shell.begin_output_sync();
        if owned && !self.overview_owns_input() {
            self.finish_overview_change();
        }
    }

    pub(crate) fn sync_outputs(
        &mut self,
        display: &DisplayHandle,
        mut active: Vec<(Output, Size<i32, Logical>)>,
    ) {
        self.begin_output_change();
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
                    entry.frame.update_mode(&output);
                    entry
                }
                None => {
                    self.frame_diagnostics.output_registered(&output.name());
                    let global = output.create_global::<Self>(display);
                    info!(output = output.name(), ?size, "advertised Wayland output");
                    RegisteredOutput {
                        frame: super::frame::OutputFrameState::new(&output),
                        output,
                        global,
                        size,
                    }
                }
            };
            outputs.push(entry);
        }

        for entry in previous {
            self.frame_diagnostics.output_retired(&entry.output.name());
            for assignment in self.surface_output_assignments() {
                entry.output.leave(&assignment.surface);
            }
            display.disable_global::<Self>(entry.global.clone());
            self.retired_output_globals.push(entry.global);
            info!(output = entry.output.name(), "retired Wayland output");
        }

        self.outputs = outputs;
        self.config_error_bars.outputs_changed();
        self.mode_indicator.outputs_changed();
        self.quit_confirmation.outputs_changed();
        self.switcher_outputs_changed();
        self.bindings_overlay_outputs_changed();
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
        self.shell.set_overview_output_scales(
            self.outputs
                .iter()
                .map(|registered| {
                    (
                        registered.output.name(),
                        registered.output.current_scale().fractional_scale(),
                    )
                })
                .collect(),
        );
        self.shell.finish_output_sync(&work_areas);
        self.rebuild_hot_corners();
        self.sync_x11_output_policy();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, InputTime::now());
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
        let time = InputTime::now();
        self.suspend_pointer_interactions(PointerSuspension::Topology, time);
        self.cancel_window_grab();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, time);
        self.redraw_requested = true;
        true
    }

    pub(crate) fn resize_output(&mut self, size: Size<i32, Logical>) {
        self.begin_output_change();
        if let Some(output) = self.outputs.first_mut() {
            output.size = size;
        }
        self.config_error_bars.outputs_changed();
        self.mode_indicator.outputs_changed();
        self.quit_confirmation.outputs_changed();
        self.switcher_outputs_changed();
        self.bindings_overlay_outputs_changed();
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
        self.shell.set_overview_output_scales(
            self.outputs
                .iter()
                .map(|registered| {
                    (
                        registered.output.name(),
                        registered.output.current_scale().fractional_scale(),
                    )
                })
                .collect(),
        );
        self.shell.finish_output_sync(&work_areas);
        self.rebuild_hot_corners();
        self.sync_x11_output_policy();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.reconfigure_layer_popups();
        self.sync_surface_output_membership();
        self.repair_popup_grab();
        self.repair_keyboard_focus();
        self.repair_pointer();
        self.resume_pointer_interactions(PointerSuspension::Topology, InputTime::now());
        self.redraw_requested = true;
    }

    pub(crate) fn apply_output_render_state(
        &mut self,
        output: &Output,
        states: &RenderElementStates,
        render_feedback: &DmabufFeedback,
        scanout_feedback: &DmabufFeedback,
        submitted: bool,
    ) {
        let output_name = output.name();
        let output_geometry = self
            .outputs
            .iter()
            .find(|entry| entry.output == *output)
            .map(|entry| Rectangle::new(entry.output.current_location(), entry.size));
        let scene_surfaces = self
            .scene_surfaces()
            .into_iter()
            .filter(|surface| {
                output_geometry
                    .is_some_and(|geometry| surface.visible_on_output(&output_name, geometry))
            })
            .collect::<Vec<_>>();
        for surface in &scene_surfaces {
            apply_surface_render_state(
                &surface.surface,
                output,
                &self.outputs,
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
        let cursor_surface = cursor_on_output
            .then(|| self.cursor_surface().cloned())
            .flatten();
        if let Some(surface) = cursor_surface.as_ref() {
            apply_surface_render_state(
                surface,
                output,
                &self.outputs,
                states,
                render_feedback,
                scanout_feedback,
            );
        }
        let dnd_icon_surface = output_geometry
            .is_some_and(|geometry| self.dnd_icon_on_output(geometry))
            .then(|| self.dnd_icon_surface().cloned())
            .flatten();
        if let Some(surface) = dnd_icon_surface.as_ref() {
            apply_surface_render_state(
                surface,
                output,
                &self.outputs,
                states,
                render_feedback,
                scanout_feedback,
            );
        }

        if submitted {
            self.record_output_render_submission(output, states);
        }
    }

    pub(crate) fn record_output_render_submission(
        &mut self,
        output: &Output,
        states: &RenderElementStates,
    ) {
        if !self.frame_diagnostics.is_enabled() {
            return;
        }
        let Some(registered) = self
            .outputs
            .iter()
            .find(|registered| registered.output == *output)
        else {
            return;
        };
        let output_name = output.name();
        let output_geometry = Rectangle::new(output.current_location(), registered.size);
        let mut roots = self
            .scene_surfaces()
            .into_iter()
            .filter(|surface| surface.visible_on_output(&output_name, output_geometry))
            .map(|surface| surface.surface)
            .collect::<Vec<_>>();
        if output_geometry
            .to_f64()
            .contains(self.input.pointer_location)
            && let Some(surface) = self.cursor_surface().cloned()
        {
            roots.push(surface);
        }
        if self.dnd_icon_on_output(output_geometry)
            && let Some(surface) = self.dnd_icon_surface().cloned()
        {
            roots.push(surface);
        }

        self.frame_diagnostics.begin_output_submission(&output_name);
        for root in roots {
            self.frame_diagnostics
                .record_rendered_surface_tree(&output_name, &root, states);
        }
    }

    fn output_descriptors(&self) -> Vec<OutputDescriptor> {
        self.outputs
            .iter()
            .filter(|output| output.size.w > 0 && output.size.h > 0)
            .map(|output| {
                let location = output.output.current_location();
                let properties = output.output.physical_properties();
                let name = output.output.name();
                let descriptor = OutputDescriptor::new(
                    OutputIdentity::new(
                        &name,
                        &properties.make,
                        &properties.model,
                        &properties.serial_number,
                    ),
                    name.clone(),
                    crate::layout::LayoutRect::new(
                        (location.x, location.y),
                        (output.size.w, output.size.h),
                    ),
                );
                match self
                    .monitor_identities
                    .iter()
                    .find(|identity| identity.connector == name)
                {
                    Some(identity) => descriptor.with_monitor_identity(identity.clone()),
                    None => descriptor,
                }
            })
            .collect()
    }
}

fn apply_surface_render_state(
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
    output: &Output,
    active_outputs: &[RegisteredOutput],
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
            |current_output, current_state, next_output, next_state| {
                select_live_primary_output(
                    active_outputs
                        .iter()
                        .any(|registered| registered.output == *current_output),
                    next_output,
                    || {
                        default_primary_scanout_output_compare(
                            current_output,
                            current_state,
                            next_output,
                            next_state,
                        )
                    },
                )
            },
        );
    });
    send_dmabuf_feedback_surface_tree(
        surface,
        output,
        surface_primary_scanout_output,
        |surface, _| select_dmabuf_feedback(surface, states, render_feedback, scanout_feedback),
    );
}

fn select_live_primary_output<'a>(
    current_is_active: bool,
    next_output: &'a Output,
    default: impl FnOnce() -> &'a Output,
) -> &'a Output {
    if current_is_active {
        default()
    } else {
        next_output
    }
}

#[cfg(test)]
mod tests {
    use smithay::output::{Output, PhysicalProperties, Subpixel};

    use super::select_live_primary_output;

    #[test]
    fn retired_primary_output_cannot_defeat_its_replacement() {
        let retired = test_output("DP-4");
        let replacement = test_output("DP-4");

        let selected = select_live_primary_output(false, &replacement, || &retired);

        assert_eq!(selected, &replacement);
        assert_ne!(selected, &retired);
    }

    #[test]
    fn active_primary_output_keeps_smithay_selection_policy() {
        let current = test_output("DP-2");
        let candidate = test_output("DP-4");

        let selected = select_live_primary_output(true, &candidate, || &current);

        assert_eq!(selected, &current);
    }

    fn test_output(name: &str) -> Output {
        Output::new(
            name.to_owned(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Test".to_owned(),
                serial_number: "Test".to_owned(),
            },
        )
    }
}
