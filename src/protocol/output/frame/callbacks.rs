use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use smithay::{
    desktop::utils::{send_frames_surface_tree, surface_primary_scanout_output},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::compositor::{
        SurfaceAttributes, SurfaceData, TraversalAction, with_surface_tree_downward,
    },
};

use super::super::State;

const FRAME_CALLBACK_OVERDUE: Duration = Duration::from_millis(995);

#[derive(Default)]
struct SurfaceFrameCycle {
    last_sent: RefCell<Option<(Output, u64)>>,
}

impl State {
    pub(crate) fn send_frame_callbacks(&mut self, output: &Output, time: Duration) {
        let Some((output_geometry, sequence)) = self
            .outputs
            .iter()
            .find(|registered| registered.output == *output)
            .map(|registered| {
                (
                    smithay::utils::Rectangle::new(
                        registered.output.current_location(),
                        registered.size,
                    ),
                    registered.frame.callback_sequence(),
                )
            })
        else {
            return;
        };
        let output_name = output.name();
        let mut sent = 0_u64;
        for surface in self
            .scene_surfaces()
            .into_iter()
            .filter(|surface| surface.visible_on_output(&output_name, output_geometry))
        {
            let callbacks = send_paced_surface_tree(&surface.surface, output, time, sequence);
            self.frame_diagnostics
                .record_callbacks(&surface.surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }

        if output_geometry
            .to_f64()
            .contains(self.input.pointer_location)
            && let Some(surface) = self.cursor_surface().cloned()
        {
            let callbacks = send_paced_surface_tree(&surface, output, time, sequence);
            self.frame_diagnostics.record_callbacks(&surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }
        if self.dnd_icon_on_output(output_geometry)
            && let Some(surface) = self.dnd_icon_surface().cloned()
        {
            let callbacks = send_paced_surface_tree(&surface, output, time, sequence);
            self.frame_diagnostics.record_callbacks(&surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.callbacks_sent = registered.frame.callbacks_sent.saturating_add(sent);
        }
    }

    pub(super) fn output_has_pending_callbacks(&self, output: &Output) -> bool {
        let Some(registered) = self
            .outputs
            .iter()
            .find(|registered| registered.output == *output)
        else {
            return false;
        };
        let output_geometry =
            smithay::utils::Rectangle::new(registered.output.current_location(), registered.size);
        let output_name = output.name();
        self.scene_surfaces()
            .into_iter()
            .filter(|surface| surface.visible_on_output(&output_name, output_geometry))
            .any(|surface| surface_tree_has_callbacks(&surface.surface))
            || (output_geometry
                .to_f64()
                .contains(self.input.pointer_location)
                && self
                    .cursor_surface()
                    .is_some_and(surface_tree_has_callbacks))
            || (self.dnd_icon_on_output(output_geometry)
                && self
                    .dnd_icon_surface()
                    .is_some_and(surface_tree_has_callbacks))
    }
}

fn send_paced_surface_tree(
    root: &WlSurface,
    output: &Output,
    time: Duration,
    sequence: u64,
) -> u64 {
    let mut sent = 0_u64;
    send_frames_surface_tree(
        root,
        output,
        time,
        Some(FRAME_CALLBACK_OVERDUE),
        |surface, states| paced_primary_output(surface, states, output, sequence, &mut sent),
    );
    sent
}

fn paced_primary_output(
    surface: &WlSurface,
    states: &SurfaceData,
    output: &Output,
    sequence: u64,
    sent: &mut u64,
) -> Option<Output> {
    if surface_primary_scanout_output(surface, states)
        .as_ref()
        .is_some_and(|primary| primary != output)
    {
        return None;
    }

    let pending = states
        .cached_state
        .get::<SurfaceAttributes>()
        .current()
        .frame_callbacks
        .len() as u64;
    if pending == 0 {
        return Some(output.clone());
    }

    let cycle = states.data_map.get_or_insert(SurfaceFrameCycle::default);
    let mut last_sent = cycle.last_sent.borrow_mut();
    if last_sent
        .as_ref()
        .is_some_and(|(last_output, last_sequence)| {
            last_output == output && *last_sequence == sequence
        })
    {
        return None;
    }
    *last_sent = Some((output.clone(), sequence));
    *sent = sent.saturating_add(pending);
    Some(output.clone())
}

fn surface_tree_has_callbacks(root: &WlSurface) -> bool {
    let pending = Cell::new(false);
    with_surface_tree_downward(
        root,
        (),
        |_, _, &()| TraversalAction::DoChildren(()),
        |_, states, &()| {
            pending.set(
                pending.get()
                    || !states
                        .cached_state
                        .get::<SurfaceAttributes>()
                        .current()
                        .frame_callbacks
                        .is_empty(),
            );
        },
        |_, _, &()| !pending.get(),
    );
    pending.get()
}
