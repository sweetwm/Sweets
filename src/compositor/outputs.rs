use sweets_config::{MonitorPower, MonitorPowerTarget, MonitorRule};
use sweets_ipc::{ErrorCode, IpcError, OutputTransform, Transform};
use tracing::{debug, info, warn};

use super::State;
use crate::backend::BackendOutputConfigError;

impl State {
    pub(super) fn enabled_output_names(&self) -> impl Iterator<Item = &str> {
        self.output_management_snapshot()
            .iter()
            .filter(|output| output.enabled)
            .map(|output| output.name.as_str())
    }

    pub(super) fn apply_monitor_power_binding(
        &mut self,
        power: MonitorPower,
        target: &MonitorPowerTarget,
    ) {
        let outputs: Vec<String> = match target {
            MonitorPowerTarget::Selected => self
                .selected_output_name()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            MonitorPowerTarget::Output(selector) => self
                .output_matching(selector)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            MonitorPowerTarget::All => self.enabled_output_names().map(str::to_owned).collect(),
        };
        if outputs.is_empty() {
            debug!(?target, "monitor power binding found no enabled output");
            return;
        }
        let powered = match power {
            MonitorPower::On => true,
            MonitorPower::Off => false,
            MonitorPower::Toggle => !outputs.iter().any(|output| self.output_is_powered(output)),
        };
        for output in outputs {
            match self.apply_output_power(&output, powered) {
                Ok(true) => info!(%output, powered, "applied monitor power binding"),
                Ok(false) => debug!(%output, powered, "monitor power binding was a no-op"),
                Err(error) => debug!(%output, powered, %error, "monitor power binding was refused"),
            }
        }
        self.sync_output_administration();
    }

    pub(super) fn ipc_output_transform(
        &mut self,
        request: &OutputTransform,
    ) -> Result<bool, IpcError> {
        let mut heads = self.output_management_snapshot().to_vec();
        let head = heads
            .iter_mut()
            .find(|head| head.name == request.output.0)
            .ok_or_else(|| IpcError::new(ErrorCode::NotFound, "output ID was not found"))?;
        if !head.enabled || !head.powered || !self.backend.rendering_active() {
            return Err(IpcError::new(
                ErrorCode::Unavailable,
                "output is disabled, powered off or the session is inactive",
            ));
        }
        let transform = match request.transform {
            Transform::Normal => sweets_config::MonitorTransform::Normal,
            Transform::Rotate90 => sweets_config::MonitorTransform::Rotate90,
            Transform::Rotate180 => sweets_config::MonitorTransform::Rotate180,
            Transform::Rotate270 => sweets_config::MonitorTransform::Rotate270,
            Transform::Flipped => sweets_config::MonitorTransform::Flipped,
            Transform::Flipped90 => sweets_config::MonitorTransform::Flipped90,
            Transform::Flipped180 => sweets_config::MonitorTransform::Flipped180,
            Transform::Flipped270 => sweets_config::MonitorTransform::Flipped270,
        };
        if head.transform == transform {
            return Ok(false);
        }
        head.transform = transform;
        let rules = crate::protocol::rules_from_heads(&heads).ok_or_else(|| {
            IpcError::new(
                ErrorCode::Unavailable,
                "current output configuration cannot be represented",
            )
        })?;
        self.apply_runtime_outputs(&rules)
            .map_err(output_transform_error)
    }

    fn preserve_monitor_policy(&self, rules: &[MonitorRule]) -> Vec<MonitorRule> {
        let current = self
            .backend
            .current_monitor_rules(self.active_config.current().monitor_rules());
        let resolved = self.backend.resolve_monitor_rules(&current);
        rules
            .iter()
            .map(|rule| {
                let Some(previous) = resolved
                    .iter()
                    .find(|previous| previous.connector() == rule.connector())
                else {
                    return rule.clone();
                };
                rule.clone()
                    .with_presentation(previous.background().cloned(), previous.focus_at_startup())
                    .with_layout(previous.style(), previous.struts(), previous.scrolling())
            })
            .collect()
    }

    fn apply_runtime_outputs(
        &mut self,
        rules: &[MonitorRule],
    ) -> Result<bool, BackendOutputConfigError> {
        let rules = self.preserve_monitor_policy(rules);
        self.backend.validate_runtime_monitor_rules(&rules)?;
        // retain the old desktop before backend output handles change geometry
        self.capture_output_presentation();
        let result = self.backend.apply_runtime_monitor_rules(&rules);
        self.sync_retired_gamma_controls();
        if matches!(result, Ok(false)) {
            self.release_idle_output_presentation();
            self.sync_output_administration();
        } else {
            self.reconcile_runtime_outputs();
        }
        result
    }

    pub(super) fn reconcile_runtime_outputs(&mut self) {
        let workspace_rules = self.active_config.current().workspace_rules().to_vec();
        let display = self.display_handle.clone();
        let outputs = self.backend.outputs();
        let power_states = self.backend.output_power_states();
        let dma_configs = self.backend.capture_dma_configs();
        self.sync_outputs_with_workspace_rules(&display, outputs, &workspace_rules);
        self.sync_output_power_modes(&power_states);
        self.update_capture_dma_configs(dma_configs);
        self.capture_engine.invalidate();
        self.sync_output_administration();
    }

    pub(super) fn process_output_management_requests(&mut self) {
        for request in self.take_output_management_requests() {
            if !self.output_management_request_is_current(&request) {
                request.cancelled();
                continue;
            }
            let result = if request.apply {
                self.apply_runtime_outputs(&request.rules)
            } else {
                self.backend
                    .validate_runtime_monitor_rules(&request.rules)
                    .map(|()| false)
            };
            match result {
                Ok(changed) => {
                    if request.apply {
                        info!(changed, "applied runtime output-management override");
                    }
                    request.succeeded();
                }
                Err(error) => {
                    warn!(%error, apply = request.apply, "rejected output-management configuration");
                    request.failed();
                }
            }
        }
    }
}

fn output_transform_error(error: BackendOutputConfigError) -> IpcError {
    let code = match &error {
        BackendOutputConfigError::Placement(_)
        | BackendOutputConfigError::Policy(_)
        | BackendOutputConfigError::Native(
            crate::backend::NativeBackendError::OutputPlacement(_)
            | crate::backend::NativeBackendError::OutputConfig(_),
        ) => ErrorCode::InvalidRequest,
        _ => ErrorCode::Unavailable,
    };
    IpcError::new(code, super::ipc::bounded(&error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backend::NativeBackendError, desktop::OutputPlacementError};

    #[test]
    fn invalid_output_geometry_has_the_same_ipc_error_on_native_and_test_backends() {
        let geometry = || OutputPlacementError::CoordinateOverflow {
            output: "DP-1".to_owned(),
        };
        for error in [
            BackendOutputConfigError::Placement(geometry()),
            BackendOutputConfigError::Native(NativeBackendError::OutputPlacement(geometry())),
        ] {
            assert_eq!(
                output_transform_error(error).code,
                ErrorCode::InvalidRequest
            );
        }
        assert_eq!(
            output_transform_error(BackendOutputConfigError::Unsupported("inactive")).code,
            ErrorCode::Unavailable
        );
    }
}
