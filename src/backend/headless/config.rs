use super::HeadlessBackend;
use crate::{
    backend::{
        BackendOutputConfigError,
        output_config::{ConnectedOutput, logical_output_size, smithay_transform},
    },
    desktop::{
        OutputPlacement, OutputPlacementError, OutputPlacementInput, resolve_output_placements,
    },
};
use sweets_config::{MonitorRule, MonitorTransform, applicable_monitor_rule};

impl HeadlessBackend {
    pub(crate) fn monitor_placements(
        &self,
        rules: &[MonitorRule],
    ) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
        let inputs = self
            .outputs
            .iter()
            .filter(|output| output.enabled)
            .map(|output| {
                let transform = self.transform_for(output, rules);
                let size = logical_output_size(
                    (output.physical_size.w, output.physical_size.h),
                    output.scale,
                    transform,
                )
                .ok_or_else(|| OutputPlacementError::InvalidSize {
                    output: output.output.name(),
                    size: (0, 0),
                })?;
                Ok(OutputPlacementInput::new(output.output.name(), size))
            })
            .collect::<Result<Vec<_>, OutputPlacementError>>()?;
        let connected = self.connected_for_resolution();
        resolve_output_placements(
            inputs,
            rules,
            connected.iter().map(ConnectedOutput::monitor_identity),
        )
    }

    fn transform_for(
        &self,
        output: &super::HeadlessOutput,
        rules: &[MonitorRule],
    ) -> MonitorTransform {
        let name = output.output.name();
        let identity = sweets_config::MonitorIdentity {
            connector: &name,
            make: output.identity.make.as_deref(),
            model: output.identity.model.as_deref(),
            serial: output.identity.serial.as_deref(),
        };
        applicable_monitor_rule(rules, &identity)
            .and_then(MonitorRule::transform)
            .unwrap_or_default()
    }

    pub(crate) fn validate_runtime_rules(
        &self,
        rules: &[MonitorRule],
    ) -> Result<(), BackendOutputConfigError> {
        for head in self.output_head_snapshots() {
            let Some(rule) = rules
                .iter()
                .find(|rule| rule.connector() == Some(head.name.as_str()))
            else {
                return Err(BackendOutputConfigError::Unsupported(
                    "headless runtime configuration must name every output",
                ));
            };
            let mode = rule
                .mode()
                .and_then(sweets_config::MonitorModeRequest::exact);
            if mode.is_some_and(|mode| {
                (i32::from(mode.width()), i32::from(mode.height())) != head.current_mode.size
            }) || rule
                .refresh()
                .is_some_and(|refresh| refresh.millihertz() != head.current_mode.refresh_millihertz)
                || rule.scale().is_some_and(|scale| {
                    scale != sweets_config::MonitorScaleRequest::Fixed(head.scale)
                })
                || rule
                    .enabled()
                    .is_some_and(|enabled| enabled != head.enabled)
            {
                return Err(BackendOutputConfigError::Unsupported(
                    "headless runtime mode, scale and enablement changes are unsupported",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn apply_monitor_transforms(
        &mut self,
        rules: &[MonitorRule],
        runtime: bool,
    ) -> Result<bool, BackendOutputConfigError> {
        if runtime {
            self.validate_runtime_rules(rules)?;
        }
        let placements = self
            .monitor_placements(rules)
            .map_err(BackendOutputConfigError::Placement)?;
        let transforms = self
            .outputs
            .iter()
            .map(|output| self.transform_for(output, rules))
            .collect::<Vec<_>>();
        let mut changed = false;
        for (output, transform) in self.outputs.iter_mut().zip(transforms) {
            output.runtime_monitor_override = runtime;
            let name = output.output.name();
            let identity = sweets_config::MonitorIdentity {
                connector: &name,
                make: output.identity.make.as_deref(),
                model: output.identity.model.as_deref(),
                serial: output.identity.serial.as_deref(),
            };
            output.background_override = applicable_monitor_rule(rules, &identity)
                .and_then(MonitorRule::background)
                .cloned();
            changed |= output.scene_renderer.set_background(
                output
                    .background_override
                    .as_ref()
                    .unwrap_or(&self.background),
            );
            if output.transform == transform {
                continue;
            }
            output.transform = transform;
            let physical = if transform.swaps_axes() {
                smithay::utils::Size::from((output.physical_size.h, output.physical_size.w))
            } else {
                output.physical_size
            };
            output.logical_size = super::logical_size(physical, output.scale);
            output.output.change_current_state(
                None,
                Some(smithay_transform(transform)),
                None,
                None,
            );
            output.damage_tracker =
                smithay::backend::renderer::damage::OutputDamageTracker::from_output(
                    &output.output,
                );
            output.presented_secure = false;
            changed = true;
        }
        self.apply_sdr_brightness(rules);
        Ok(self.apply_output_placements(&placements) || changed)
    }
}
