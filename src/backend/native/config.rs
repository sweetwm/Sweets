use std::collections::HashMap;

use smithay::output::Output;
use tracing::{debug, info, warn};

use super::{NativeBackend, NativeBackendError};
use crate::{
    backend::output_config::{
        ConnectedOutput, DesiredOutputState, OutputConfigError, resolve_desired_outputs,
    },
    desktop::{OutputPlacement, OutputPlacementInput},
};

impl NativeBackend {
    pub(crate) fn placement_inputs(&self) -> Vec<OutputPlacementInput> {
        self.outputs()
            .into_iter()
            .map(|(output, size)| OutputPlacementInput::new(output.name(), (size.w, size.h)))
            .collect()
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        let mut changed = false;
        for output in self
            .devices
            .values_mut()
            .flat_map(super::device::NativeDrmDevice::outputs_mut)
        {
            let Some(placement) = placements
                .iter()
                .find(|placement| placement.name() == output.name())
            else {
                continue;
            };
            let location = output.output().current_location();
            if (location.x, location.y) == placement.location() {
                continue;
            }
            output.set_position(placement.location());
            changed = true;
        }
        changed
    }

    pub(crate) fn apply_monitor_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<bool, NativeBackendError> {
        let previous = self.monitor_rules.clone();
        let previous_handles = self.output_handles();
        let desired = resolve_desired_outputs(&self.connected_outputs()?, rules)?;
        let placements = placements_for(&desired, rules)?;
        for device in self.devices.values() {
            device.validate_crtc_allocation(&desired)?;
        }
        match self.rebuild_to(&desired, None) {
            Ok(topology_changed) => {
                self.monitor_rules = rules.to_vec();
                let state_changed = self.apply_desired_output_states(&desired);
                let position_changed = self.apply_output_placements(&placements);
                let changed = topology_changed || state_changed || position_changed;
                log_desired_state(&desired, changed);
                Ok(changed)
            }
            Err(error) => {
                if let Err(rollback) = self.restore_rules(&previous, &previous_handles) {
                    warn!(
                        %error,
                        %rollback,
                        "output transition and bounded rollback both failed; backend is degraded"
                    );
                }
                Err(error)
            }
        }
    }

    pub(crate) fn validate_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<(), NativeBackendError> {
        let desired = resolve_desired_outputs(&self.connected_outputs()?, rules)?;
        placements_for(&desired, rules)?;
        for device in self.devices.values() {
            device.validate_crtc_allocation(&desired)?;
        }
        Ok(())
    }

    fn connected_outputs(&self) -> Result<Vec<ConnectedOutput>, NativeBackendError> {
        let mut outputs = Vec::new();
        for device in self.devices.values() {
            outputs.extend(device.connected_outputs()?);
        }
        Ok(outputs)
    }

    fn rebuild_to(
        &mut self,
        desired: &[DesiredOutputState],
        preserved_handles: Option<&HashMap<String, Output>>,
    ) -> Result<bool, NativeBackendError> {
        let mut changed = false;
        let mut ids = self.devices.keys().copied().collect::<Vec<_>>();
        ids.sort_unstable();
        for id in ids {
            if let Some(device) = self.devices.get_mut(&id) {
                changed |=
                    device.rebuild_outputs(desired, preserved_handles, &self.power_states)?;
            }
        }
        Ok(changed)
    }

    fn restore_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
        preserved_handles: &HashMap<String, Output>,
    ) -> Result<(), NativeBackendError> {
        let desired = resolve_desired_outputs(&self.connected_outputs()?, rules)?;
        let placements = placements_for(&desired, rules)?;
        self.rebuild_to(&desired, Some(preserved_handles))?;
        self.apply_desired_output_states(&desired);
        self.apply_output_placements(&placements);
        self.monitor_rules = rules.to_vec();
        Ok(())
    }

    pub(super) fn reconfigure_connected_outputs(
        &mut self,
        recovery: bool,
    ) -> Result<bool, NativeBackendError> {
        let rules = self.monitor_rules.clone();
        match self.apply_monitor_rules(&rules) {
            Ok(changed) => Ok(changed),
            Err(NativeBackendError::OutputConfig(error))
                if recovery
                    && (error == OutputConfigError::AllConnectedDisabled
                        || !self.has_outputs()) =>
            {
                warn!(
                    %error,
                    "configured monitor rules leave no recovery output; enabling backend defaults"
                );
                let desired = resolve_desired_outputs(&self.connected_outputs()?, &[])?;
                let placements = placements_for(&desired, &[])?;
                let changed = self.rebuild_to(&desired, None)?;
                let state_changed = self.apply_desired_output_states(&desired);
                Ok(self.apply_output_placements(&placements) || state_changed || changed)
            }
            Err(error) => Err(error),
        }
    }

    fn output_handles(&self) -> HashMap<String, Output> {
        self.devices
            .values()
            .flat_map(|device| device.outputs())
            .map(|output| (output.name().to_owned(), output.output().clone()))
            .collect()
    }

    fn apply_desired_output_states(&mut self, desired: &[DesiredOutputState]) -> bool {
        let mut changed = false;
        for output in self
            .devices
            .values_mut()
            .flat_map(super::device::NativeDrmDevice::outputs_mut)
        {
            let Some(target) = desired
                .iter()
                .find(|target| target.name == output.name() && target.enabled)
            else {
                continue;
            };
            changed |= output.apply_output_state(target);
        }
        changed
    }
}

fn placements_for(
    desired: &[DesiredOutputState],
    rules: &[sweets_config::MonitorRule],
) -> Result<Vec<OutputPlacement>, crate::desktop::OutputPlacementError> {
    let inputs = desired
        .iter()
        .filter(|output| output.enabled)
        .map(|output| OutputPlacementInput::new(output.name.clone(), output.logical_size()))
        .collect();
    crate::desktop::resolve_output_placements(inputs, rules)
}

fn log_desired_state(desired: &[DesiredOutputState], changed: bool) {
    for output in desired {
        if changed {
            info!(
                connector = output.name,
                enabled = output.enabled,
                mode = ?output.mode.size,
                refresh_millihertz = output.mode.refresh_millihertz,
                scale = output.scale.as_f64(),
                transform = ?output.transform,
                "applied monitor desired state"
            );
        } else {
            debug!(
                connector = output.name,
                enabled = output.enabled,
                "monitor desired state is unchanged"
            );
        }
    }
}
