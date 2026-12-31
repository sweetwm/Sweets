use smithay::{
    backend::input::InputTime,
    output::Output,
    reexports::wayland_server::{DisplayHandle, backend::GlobalId},
    utils::{Logical, Size},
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
    /// the cursor moved on, onto or off this output and no redraw has covered it
    pub(in crate::protocol) cursor_moved: bool,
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

    /// pairs a pre-apply capture with the idle drain when output geometry stays put
    pub(crate) fn release_idle_output_presentation(&mut self) {
        self.shell.release_idle_output_presentation();
    }

    /// opens an output topology change
    fn begin_output_change(&mut self) {
        self.discard_overlay_fades();
        self.suspend_pointer_interactions(PointerSuspension::Topology, InputTime::now());
        self.cancel_active_grabs();
        let owned = self.overview_owns_input();
        self.shell.begin_output_sync();
        if owned && !self.overview_owns_input() {
            self.finish_overview_change();
        }
        // layer transitions keep global rectangles too, so settling only the shell strands them
        self.settle_visual_presentation();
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
                        cursor_moved: false,
                    }
                }
            };
            outputs.push(entry);
        }

        for entry in previous {
            self.frame_diagnostics.output_retired(&entry.output.name());
            for assignment in self.surface_output_assignments() {
                assignment.for_each_surface(|surface| entry.output.leave(surface));
            }
            display.disable_global::<Self>(entry.global.clone());
            self.retired_output_globals.push(entry.global);
            info!(output = entry.output.name(), "retired Wayland output");
        }

        self.outputs = outputs;
        self.config_error_bars.outputs_changed();
        self.mode_indicator.outputs_changed();
        self.quit.outputs_changed();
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
        let work_areas = self.work_areas_with_error_bar(self.layers.work_areas(&outputs));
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
        self.quit.outputs_changed();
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
        let work_areas = self.work_areas_with_error_bar(self.layers.work_areas(&outputs));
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

#[cfg(test)]
mod tests {
    use smithay::{
        output::{Output, PhysicalProperties, Subpixel},
        reexports::wayland_server::Display,
    };

    use crate::{layout::LayoutRect, protocol::State};

    #[test]
    fn a_closing_layer_does_not_outlive_the_output_layout_it_was_frozen_in() {
        let display = Display::<State>::new().expect("test Wayland display");
        let config = sweets_config::Config::default();
        let (_worker, loader, _results) =
            crate::cursor::CursorWorker::start().expect("test cursor worker");
        let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
        let mut state =
            State::new(&display.handle(), &config, cursor, None, false).expect("test state");
        let output = Output::new(
            "A".to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        for x in [800, 0] {
            output.change_current_state(None, None, None, Some((x, 0).into()));
            state.sync_outputs(&display.handle(), vec![(output.clone(), (800, 600).into())]);
            if x == 800 {
                state
                    .layers
                    .start_close_for_test("A", LayoutRect::new((800, 0), (800, 40)));
                assert_eq!(state.layers.close_animation_members().len(), 1);
            }
        }
        assert!(state.layers.close_animation_members().is_empty());
    }
}
