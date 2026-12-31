use std::time::Duration;

use smithay::{
    backend::input::InputTime,
    output::Output,
    reexports::wayland_server::{
        DisplayHandle, Resource, backend::GlobalId, protocol::wl_output::WlOutput,
    },
    utils::{Logical, Size},
};
use tracing::info;

use super::State;
use super::pointer_extensions::PointerSuspension;
use crate::desktop::{MonitorOutputIdentity, OutputDescriptor, OutputIdentity};

/// How long the global of a removed output can still be bound. Binding it later disconnects the
/// client, and a game that is loading may take a while to read that the output is gone
pub(crate) const OUTPUT_GLOBAL_GRACE: Duration = Duration::from_secs(60);

pub(in crate::protocol) struct RegisteredOutput {
    pub(in crate::protocol) output: Output,
    global: GlobalId,
    pub(in crate::protocol) size: Size<i32, Logical>,
    pub(in crate::protocol) frame: super::frame::OutputFrameState,
    /// a moved cursor or a window that drew changed this output and no redraw has covered it
    pub(in crate::protocol) needs_redraw: bool,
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
        resource: &WlOutput,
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
                        needs_redraw: false,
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

    pub(crate) fn take_retired_output_globals(&mut self) -> Vec<GlobalId> {
        std::mem::take(&mut self.retired_output_globals)
    }

    /// frees a removed output, unless a client still has a `wl_output` for it
    pub(crate) fn remove_output_global(&mut self, global: GlobalId) {
        self.display_handle.remove_global::<Self>(global);
        self.prune_bound_outputs();
    }

    pub(in crate::protocol) fn track_bound_output(&mut self, output: Output, resource: &WlOutput) {
        self.prune_bound_outputs();
        self.bound_outputs.push((output, resource.downgrade()));
    }

    fn prune_bound_outputs(&mut self) {
        self.bound_outputs
            .retain(|(_, resource)| resource.upgrade().is_ok());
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
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        sync::Arc,
    };

    use smithay::{
        output::{Output, PhysicalProperties, Subpixel},
        reexports::wayland_server::Display,
    };

    use crate::{layout::LayoutRect, protocol::State};

    fn output(name: &str) -> Output {
        Output::new(
            name.to_owned(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        )
    }

    #[test]
    fn a_removed_output_is_freed_once_no_client_holds_it() {
        let mut display = Display::<State>::new().expect("test Wayland display");
        let config = sweets_config::Config::default();
        let (_worker, loader, _results) =
            crate::cursor::CursorWorker::start().expect("test cursor worker");
        let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
        let mut state =
            State::new(&display.handle(), &config, cursor, None, false).expect("test state");
        let removed = output("A");
        let gone = removed.downgrade();
        state.sync_outputs(&display.handle(), vec![(removed, (800, 600).into())]);

        let (socket, mut peer) = UnixStream::pair().expect("test socket pair");
        peer.set_nonblocking(true).expect("nonblocking peer");
        let data = state.new_connection_data(&socket);
        display
            .handle()
            .insert_client(socket, Arc::new(data))
            .expect("test client");
        let mut request = |state: &mut State, words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            peer.write_all(&bytes).expect("request written");
            display.dispatch_clients(state).expect("client requests");
            display.flush_clients().expect("client events");
            let mut events = Vec::new();
            let read = peer.read_to_end(&mut events);
            assert!(read.is_err(), "the client was disconnected");
            events
        };
        // wl_display.get_registry, whose events carry a name before each interface
        let globals = request(&mut state, &[1, 12 << 16 | 1, 2]);
        let bind = |interface: &str, version: u32, id: u32| {
            let mut text = interface.as_bytes().to_vec();
            text.push(0);
            let at = (0..globals.len())
                .find(|at| globals[*at..].starts_with(&text))
                .expect("advertised global");
            let word = |bytes: &[u8]| u32::from_ne_bytes(bytes.try_into().expect("word"));
            let mut words = vec![
                2,
                0,
                word(&globals[at - 8..at - 4]),
                word(&globals[at - 4..at]),
            ];
            text.resize(text.len().next_multiple_of(4), 0);
            words.extend(text.as_chunks::<4>().0.iter().map(|bytes| word(bytes)));
            words.extend([version, id]);
            words[1] = (words.len() as u32 * 4) << 16;
            words
        };
        request(&mut state, &bind("zxdg_output_manager_v1", 3, 3));
        request(&mut state, &bind("wl_output", 4, 4));

        state.sync_outputs(&state.display_handle.clone(), Vec::new());
        let globals = state.take_retired_output_globals();
        assert_eq!(globals.len(), 1);
        // a client that has not read the removal yet can still bind it
        request(&mut state, &bind("wl_output", 4, 5));
        for global in globals {
            state.remove_output_global(global);
        }
        // zxdg_output_manager_v1.get_xdg_output for the output that is gone
        request(&mut state, &[3, 16 << 16 | 1, 6, 5]);
        assert!(gone.upgrade().is_some());

        // wl_output.release for both, then the next removal frees the output
        request(&mut state, &[4, 8 << 16, 5, 8 << 16]);
        let next = output("B");
        state.sync_outputs(
            &state.display_handle.clone(),
            vec![(next, (800, 600).into())],
        );
        state.sync_outputs(&state.display_handle.clone(), Vec::new());
        for global in state.take_retired_output_globals() {
            state.remove_output_global(global);
        }
        assert!(gone.upgrade().is_none());
    }

    #[test]
    fn a_closing_layer_does_not_outlive_the_output_layout_it_was_frozen_in() {
        let display = Display::<State>::new().expect("test Wayland display");
        let config = sweets_config::Config::default();
        let (_worker, loader, _results) =
            crate::cursor::CursorWorker::start().expect("test cursor worker");
        let cursor = crate::cursor::CursorThemeState::new(config.cursor(), loader);
        let mut state =
            State::new(&display.handle(), &config, cursor, None, false).expect("test state");
        let output = output("A");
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
