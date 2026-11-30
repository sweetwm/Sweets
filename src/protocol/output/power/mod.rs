mod dispatch;

use std::collections::{HashMap, VecDeque};

use smithay::{
    output::{Output, WeakOutput},
    reexports::{
        wayland_protocols_wlr::output_power_management::v1::server::{
            zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1,
            zwlr_output_power_v1::{self, ZwlrOutputPowerV1},
        },
        wayland_server::{DisplayHandle, Resource},
    },
};
use tracing::warn;

use super::State;

const VERSION: u32 = 1;
const MAX_POWER_CONTROLS: usize = 64;
const MAX_POWER_REQUESTS: usize = 64;

pub(crate) struct OutputPowerRequest {
    pub(crate) output_name: String,
    pub(crate) powered: bool,
}

pub(in crate::protocol) struct OutputPowerState {
    modes: HashMap<String, bool>,
    controls: Vec<ZwlrOutputPowerV1>,
    pending: VecDeque<OutputPowerRequest>,
}

struct OutputPowerData {
    output: Option<WeakOutput>,
    output_name: String,
}

impl OutputPowerState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, ZwlrOutputPowerManagerV1, _>(VERSION, ());
        Self::empty()
    }

    fn empty() -> Self {
        Self {
            modes: HashMap::new(),
            controls: Vec::new(),
            pending: VecDeque::new(),
        }
    }

    fn sync_outputs(&mut self, outputs: &[Output]) {
        let names = outputs.iter().map(Output::name).collect::<Vec<_>>();
        self.sync_output_names(&names);
    }

    fn sync_output_names(&mut self, names: &[String]) {
        self.modes.retain(|name, _| names.contains(name));
        for name in names {
            self.modes.entry(name.clone()).or_insert(true);
        }
        self.controls.retain(|control| {
            let keep = control.is_alive()
                && control
                    .data::<OutputPowerData>()
                    .is_some_and(|data| names.contains(&data.output_name));
            if control.is_alive() && !keep {
                control.failed();
            }
            keep
        });
        self.pending
            .retain(|request| names.contains(&request.output_name));
    }

    fn sync_modes(&mut self, modes: &[(String, bool)]) {
        for (output_name, powered) in modes {
            self.apply(output_name, *powered);
        }
    }

    fn mode(&self, output_name: &str) -> Option<bool> {
        self.modes.get(output_name).copied()
    }

    fn queue(&mut self, output_name: String, powered: bool) -> bool {
        if let Some(request) = self
            .pending
            .iter_mut()
            .find(|request| request.output_name == output_name)
        {
            request.powered = powered;
            return true;
        }
        if self.pending.len() == MAX_POWER_REQUESTS {
            warn!("rejected output-power request above the session queue limit");
            return false;
        }
        self.pending.push_back(OutputPowerRequest {
            output_name,
            powered,
        });
        true
    }

    fn take_requests(&mut self) -> Vec<OutputPowerRequest> {
        self.pending.drain(..).collect()
    }

    fn apply(&mut self, output_name: &str, powered: bool) -> bool {
        let Some(mode) = self.modes.get_mut(output_name) else {
            return false;
        };
        if *mode == powered {
            return false;
        }
        *mode = powered;
        self.controls.retain(|control| {
            if !control.is_alive() {
                return false;
            }
            if control
                .data::<OutputPowerData>()
                .is_some_and(|data| data.output_name == output_name)
            {
                send_mode(control, powered);
            }
            true
        });
        true
    }

    fn fail(&mut self, output_name: &str) {
        self.controls.retain(|control| {
            if !control.is_alive() {
                return false;
            }
            let failed = control
                .data::<OutputPowerData>()
                .is_some_and(|data| data.output_name == output_name);
            if failed {
                control.failed();
            }
            !failed
        });
    }
}

impl State {
    pub(crate) fn sync_output_power(&mut self) {
        let outputs = self
            .outputs
            .iter()
            .map(|output| output.output.clone())
            .collect::<Vec<_>>();
        self.output_power.sync_outputs(&outputs);
    }

    pub(crate) fn take_output_power_requests(&mut self) -> Vec<OutputPowerRequest> {
        self.output_power.take_requests()
    }

    pub(crate) fn sync_output_power_modes(&mut self, modes: &[(String, bool)]) {
        self.output_power.sync_modes(modes);
        self.rebuild_hot_corners();
        let mut released_output = false;
        for (output_name, powered) in modes {
            self.set_output_frame_active(output_name, *powered);
            self.session_lock_output_power_changed(output_name, *powered);
            released_output |= !powered;
        }
        if released_output {
            self.cancel_unpowered_strip_pan();
            let names = modes
                .iter()
                .filter(|(_, powered)| !powered)
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>();
            self.shell.hide_scratchpads_on_outputs(&names);
            self.settle_visual_presentation();
            self.release_unpresented_timing(crate::frame::monotonic_now());
        }
    }

    pub(crate) fn output_power_applied(&mut self, output_name: &str, powered: bool) {
        let changed = self.output_power.apply(output_name, powered);
        if changed {
            self.invalidate_capture_generation();
            self.rebuild_hot_corners();
        }
        self.set_output_frame_active(output_name, powered);
        self.session_lock_output_power_changed(output_name, powered);
        if powered {
            self.redraw_requested = true;
        } else {
            self.cancel_unpowered_strip_pan();
            self.shell
                .hide_scratchpads_on_outputs(&[output_name.to_owned()]);
            self.settle_visual_presentation();
            self.release_unpresented_timing(crate::frame::monotonic_now());
            self.cancel_dnd_grab();
        }
    }

    pub(crate) fn output_power_failed(&mut self, output_name: &str) {
        self.output_power.fail(output_name);
    }

    pub(crate) fn output_is_powered(&self, output_name: &str) -> bool {
        self.output_power.mode(output_name).unwrap_or(true)
    }
}

fn send_mode(control: &ZwlrOutputPowerV1, powered: bool) {
    control.mode(if powered {
        zwlr_output_power_v1::Mode::On
    } else {
        zwlr_output_power_v1::Mode::Off
    });
}

#[cfg(test)]
mod tests {
    use super::OutputPowerState;

    #[test]
    fn temporary_power_retains_active_output_but_configured_removal_retires_it() {
        let name = "DP-4".to_owned();
        let mut state = OutputPowerState::empty();
        state.sync_output_names(std::slice::from_ref(&name));

        assert!(state.queue(name.clone(), false));
        let request = state.take_requests().pop().expect("queued request");
        assert!(state.apply(&request.output_name, request.powered));
        assert!(!state.apply(&request.output_name, request.powered));
        assert_eq!(state.mode(&name), Some(false));

        assert!(state.queue(name.clone(), true));
        state.sync_output_names(&[]);
        assert_eq!(state.mode(&name), None);
        assert!(state.take_requests().is_empty());
    }
}
