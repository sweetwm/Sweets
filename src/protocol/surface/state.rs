use std::cell::Cell;

use smithay::{
    desktop::utils::with_surfaces_surface_tree,
    output::Output,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::Rectangle,
    wayland::{
        compositor::{
            SurfaceData, TraversalAction, send_surface_state, with_states,
            with_surface_tree_downward,
        },
        fractional_scale::with_fractional_scale,
    },
};

use super::State;

impl State {
    /// sends output leaves only while the surface resource can still receive events.
    pub(in crate::protocol) fn leave_surface_outputs(&self, surface: &WlSurface) {
        if !surface.is_alive() {
            return;
        }

        for output in &self.outputs {
            output.output.leave(surface);
        }
    }

    pub(in crate::protocol) fn leave_surface_tree_outputs(&self, root: &WlSurface) {
        if root.is_alive() {
            with_surfaces_surface_tree(root, |surface, _| self.leave_surface_outputs(surface));
        }
    }

    pub(crate) fn sync_surface_output_membership(&self) {
        for assignment in self.surface_output_assignments() {
            let assigned_output = self
                .outputs
                .iter()
                .find(|output| {
                    assignment.preferred.as_deref() == Some(output.output.name().as_str())
                })
                .map(|output| output.output.clone());
            for output in &self.outputs {
                let output_name = output.output.name();
                let entered = assignment.entered.contains(&output_name);
                assignment.for_each_surface(|surface| {
                    if entered {
                        output.output.enter(surface);
                    } else {
                        output.output.leave(surface);
                    }
                });
            }
            if let Some(output) = assigned_output {
                sync_surface_tree_state(&assignment.surface, &output);
                self.color_management
                    .follow_output(&assignment.surface, &output);
            }
        }
        self.sync_cursor_surface_state();
        self.sync_dnd_icon_state();
    }

    pub(in crate::protocol) fn sync_new_subsurface_state(
        &self,
        surface: &WlSurface,
        parent: &WlSurface,
    ) {
        if self.layers.surface_is_visible(parent) {
            self.sync_surface_output_membership();
        } else if let Some(output) = self.output_for_surface(parent) {
            sync_surface_state(surface, &output);
        }
    }

    pub(in crate::protocol) fn sync_fractional_scale_subscription(&self, surface: &WlSurface) {
        let output = self.output_for_surface(surface).or_else(|| {
            let selected = self.shell.selected_output_name()?;
            self.outputs
                .iter()
                .find(|output| output.output.name() == selected)
                .map(|output| output.output.clone())
        });
        if let Some(output) = output {
            sync_surface_state(surface, &output);
        }
    }

    pub(in crate::protocol) fn sync_cursor_surface_state(&self) {
        let Some(surface) = self.cursor_surface() else {
            return;
        };
        let location = self.input.pointer_location;
        let output = self.outputs.iter().find(|output| {
            Rectangle::new(output.output.current_location(), output.size)
                .to_f64()
                .contains(location)
        });
        if let Some(output) = output {
            sync_surface_state(surface, &output.output);
        }
    }

    pub(in crate::protocol) fn output_for_surface(&self, target: &WlSurface) -> Option<Output> {
        if self
            .dnd_icon_surface()
            .is_some_and(|root| surface_tree_contains(root, target))
        {
            let location = self.input.pointer_location;
            return self
                .outputs
                .iter()
                .find(|output| {
                    Rectangle::new(output.output.current_location(), output.size)
                        .to_f64()
                        .contains(location)
                })
                .map(|output| output.output.clone());
        }
        self.surface_output_assignments()
            .into_iter()
            .find(|assignment| surface_tree_contains(&assignment.surface, target))
            .and_then(|assignment| {
                let assigned = assignment.preferred?;
                self.outputs
                    .iter()
                    .find(|output| output.output.name() == assigned)
                    .map(|output| output.output.clone())
            })
    }
}

pub(in crate::protocol) fn sync_surface_tree_state(root: &WlSurface, output: &Output) {
    with_surface_tree_downward(
        root,
        output.clone(),
        |_, _, output| TraversalAction::DoChildren(output.clone()),
        send_preferred_state,
        |_, _, _| true,
    );
}

fn sync_surface_state(surface: &WlSurface, output: &Output) {
    with_states(surface, |data| {
        send_preferred_state(surface, data, output);
    });
}

fn send_preferred_state(surface: &WlSurface, data: &SurfaceData, output: &Output) {
    let scale = output.current_scale();
    send_surface_state(
        surface,
        data,
        scale.integer_scale(),
        output.current_transform(),
    );
    with_fractional_scale(data, |fractional| {
        fractional.set_preferred_scale(scale.fractional_scale());
    });
}

pub(in crate::protocol) fn surface_tree_contains(root: &WlSurface, target: &WlSurface) -> bool {
    if root == target {
        return true;
    }
    let found = Cell::new(false);
    with_surface_tree_downward(
        root,
        (),
        |_, _, &()| TraversalAction::DoChildren(()),
        |surface, _, &()| {
            if surface == target {
                found.set(true);
            }
        },
        |_, _, _| !found.get(),
    );
    found.get()
}
