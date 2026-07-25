use std::time::Duration;

use smithay::{
    desktop::utils::send_frames_surface_tree,
    output::Output,
    reexports::wayland_server::{DisplayHandle, backend::GlobalId},
    utils::{Logical, Rectangle, Size},
};
use tracing::info;

use super::State;

pub(super) struct RegisteredOutput {
    pub(super) output: Output,
    global: GlobalId,
    pub(super) size: Size<i32, Logical>,
}

impl State {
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
        let previous_primary = self.outputs.first().map(|entry| entry.output.clone());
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
            display.disable_global::<Self>(entry.global.clone());
            self.retired_output_globals.push(entry.global);
            info!(output = entry.output.name(), "retired Wayland output");
        }

        let current_primary = outputs.first().map(|entry| entry.output.clone());
        if previous_primary != current_primary {
            let surfaces = self.shell.scene_surfaces();
            if let Some(output) = previous_primary {
                for surface in &surfaces {
                    output.leave(&surface.surface);
                }
            }
            if let Some(output) = &current_primary {
                for surface in &surfaces {
                    output.enter(&surface.surface);
                }
            }
        }

        self.shell
            .set_output_size(outputs.first().map(|entry| entry.size));
        self.outputs = outputs;
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn resize_output(&mut self, size: Size<i32, Logical>) {
        self.cancel_window_grab();
        if let Some(output) = self.outputs.first_mut() {
            output.size = size;
        }
        self.shell.set_output_size(Some(size));
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn send_frame_callbacks(&self, output: &Output, time: Duration) {
        if self.is_primary_output(output) {
            for surface in self.shell.scene_surfaces() {
                send_frames_surface_tree(
                    &surface.surface,
                    output,
                    time,
                    Some(Duration::ZERO),
                    |_, _| Some(output.clone()),
                );
            }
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

    pub(crate) fn is_primary_output(&self, output: &Output) -> bool {
        self.outputs
            .first()
            .is_some_and(|entry| entry.output == *output)
    }
}
