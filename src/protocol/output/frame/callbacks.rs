use std::{
    cell::{Cell, RefCell},
    time::Duration,
};

use smithay::{
    desktop::utils::{send_frames_surface_tree, surface_primary_scanout_output},
    output::{Output, WeakOutput},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::compositor::{
        SurfaceAttributes, SurfaceData, TraversalAction, with_surface_tree_downward,
    },
};

use super::super::State;

const FRAME_CALLBACK_OVERDUE: Duration = Duration::from_millis(995);

#[derive(Default)]
struct SurfaceFrameCycle {
    last_sent: RefCell<Option<(WeakOutput, u64)>>,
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
        let transaction_surfaces = self.shell.resize_transaction_pacing_surfaces(&output_name);
        let mut sent = 0_u64;
        for surface in self
            .scene_surfaces()
            .into_iter()
            .filter(|surface| surface.visible_on_output(&output_name, output_geometry))
        {
            let callbacks =
                send_paced_surface_tree(&surface.surface, output, time, sequence, false);
            self.frame_diagnostics
                .record_callbacks(&surface.surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }

        for surface in &transaction_surfaces {
            let callbacks = send_paced_surface_tree(surface, output, time, sequence, true);
            self.frame_diagnostics.record_callbacks(surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }

        if output_geometry
            .to_f64()
            .contains(self.input.pointer_location)
            && let Some(surface) = self.cursor_surface().cloned()
        {
            let callbacks = send_paced_surface_tree(&surface, output, time, sequence, false);
            self.frame_diagnostics.record_callbacks(&surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }
        if self.dnd_icon_on_output(output_geometry)
            && let Some(surface) = self.dnd_icon_surface().cloned()
        {
            let callbacks = send_paced_surface_tree(&surface, output, time, sequence, false);
            self.frame_diagnostics.record_callbacks(&surface, callbacks);
            sent = sent.saturating_add(callbacks);
        }
        if let Some(registered) = self
            .outputs
            .iter_mut()
            .find(|registered| registered.output == *output)
        {
            registered.frame.callbacks_sent = registered.frame.callbacks_sent.saturating_add(sent);
            if !transaction_surfaces.is_empty() {
                registered
                    .frame
                    .schedule_no_damage(&output_name, crate::frame::monotonic_now());
            }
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
    transaction_participant: bool,
) -> u64 {
    let mut sent = 0_u64;
    send_frames_surface_tree(
        root,
        output,
        time,
        Some(FRAME_CALLBACK_OVERDUE),
        |surface, states| {
            paced_primary_output(
                surface,
                states,
                output,
                sequence,
                transaction_participant,
                &mut sent,
            )
        },
    );
    sent
}

fn paced_primary_output(
    surface: &WlSurface,
    states: &SurfaceData,
    output: &Output,
    sequence: u64,
    transaction_participant: bool,
    sent: &mut u64,
) -> Option<Output> {
    let primary_matches =
        surface_primary_scanout_output(surface, states).map(|primary| primary == *output);
    if !frame_output_is_eligible(transaction_participant, primary_matches) {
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
    *last_sent = Some((output.downgrade(), sequence));
    *sent = sent.saturating_add(pending);
    Some(output.clone())
}

fn frame_output_is_eligible(transaction_participant: bool, primary_matches: Option<bool>) -> bool {
    transaction_participant || primary_matches != Some(false)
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

#[cfg(test)]
mod tests {
    use smithay::output::{Output, PhysicalProperties, Subpixel};

    use super::{SurfaceFrameCycle, frame_output_is_eligible};

    #[test]
    fn frame_pacing_does_not_keep_a_retired_output_alive() {
        let output = Output::new(
            "DP-4".to_owned(),
            PhysicalProperties {
                size: (600, 340).into(),
                subpixel: Subpixel::Unknown,
                make: "Sweets".to_owned(),
                model: "Test".to_owned(),
                serial_number: "Test".to_owned(),
            },
        );
        let weak = output.downgrade();
        let cycle = SurfaceFrameCycle::default();
        cycle.last_sent.replace(Some((output.downgrade(), 1)));

        drop(output);

        assert!(!weak.is_alive());
        assert!(cycle.last_sent.borrow().as_ref().is_some());
    }

    #[test]
    fn held_transaction_output_overrides_stale_primary_attribution() {
        assert!(frame_output_is_eligible(true, Some(false)));
        assert!(frame_output_is_eligible(true, Some(true)));
        assert!(!frame_output_is_eligible(false, Some(false)));
        assert!(frame_output_is_eligible(false, Some(true)));
        assert!(frame_output_is_eligible(false, None));
    }
}
