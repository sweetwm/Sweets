use std::{collections::HashMap, time::Duration};

use smithay::output::Output;
use tracing::{debug, info, warn};

use super::{NativeBackend, NativeBackendError, connector::ConnectorProbe};
use crate::{
    backend::output_config::{
        ConnectedOutput, DesiredOutputState, OutputConfigError, PanelOutcome, PanelPolicy,
        log_monitor_resolution, resolve_desired_outputs, resolve_monitor_rules,
    },
    desktop::{OutputPlacement, OutputPlacementError, OutputPlacementInput},
};

const REBUILD_RETRY_LIMIT: u8 = 3;
const REBUILD_RETRY_DELAY: Duration = Duration::from_millis(500);

/// bounded retries for an output left off because DRM refused its first frame for now.
/// An installed output retries on its own clock, but a new one has none yet
#[derive(Default)]
pub(super) struct RebuildRetry {
    refused: bool,
    attempts: u8,
}

impl RebuildRetry {
    fn take(&mut self) -> Option<Duration> {
        if !std::mem::take(&mut self.refused) {
            return None;
        }
        if self.attempts == REBUILD_RETRY_LIMIT {
            warn!("an output stays off until the next monitor event: its first frame was refused");
            self.attempts = 0;
            return None;
        }
        self.attempts += 1;
        Some(REBUILD_RETRY_DELAY)
    }
}

impl NativeBackend {
    /// the delay after which to call `refresh_outputs` again, once per refused rebuild
    pub(crate) fn take_rebuild_retry(&mut self) -> Option<Duration> {
        // activation rebuilds a paused session's outputs itself
        self.rendering_active()
            .then(|| self.rebuild_retry.take())
            .flatten()
    }

    pub(crate) fn current_placements(
        &self,
    ) -> Result<Vec<OutputPlacement>, crate::desktop::OutputPlacementError> {
        let connected = self.connected_for_resolution();
        let inputs = self
            .outputs()
            .into_iter()
            .map(|(output, size)| OutputPlacementInput::new(output.name(), (size.w, size.h)))
            .collect();
        crate::desktop::resolve_output_placements(
            inputs,
            &self.effective_monitor_rules(),
            connected.iter().map(ConnectedOutput::monitor_identity),
        )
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
        let changed = self.apply_effective_monitor_rules(rules, self.defer_while_inactive())?;
        self.monitor_rules = rules.to_vec();
        self.runtime_monitor_rules = None;
        self.recovery_monitor_rules = None;
        self.adaptive_sync_transition_failures.clear();
        Ok(changed)
    }

    pub(crate) fn apply_runtime_monitor_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<bool, NativeBackendError> {
        let effective = merge_monitor_rules(&self.monitor_rules, rules);
        let changed =
            self.apply_effective_monitor_rules(&effective, self.defer_while_inactive())?;
        self.runtime_monitor_rules = Some(rules.to_vec());
        self.recovery_monitor_rules = None;
        self.adaptive_sync_transition_failures.clear();
        Ok(changed)
    }

    /// while another session owns DRM a rebuild can only fail, and the shared
    /// config makes that routine; activation applies the requested rules instead
    fn defer_while_inactive(&self) -> bool {
        if self.rendering_active() {
            return false;
        }
        info!("monitor rules apply when this session is active again");
        true
    }

    fn apply_effective_monitor_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
        defer_rebuild: bool,
    ) -> Result<bool, NativeBackendError> {
        let connected = self.connected_outputs()?;
        let resolved = resolve_desired_outputs(&connected, rules, self.panel_policy)?;
        let desired = resolved.desired;
        self.reject_forced_hdr(&desired)?;
        validate_render_budgets(&desired, &self.accepted_render_budgets)?;
        if defer_rebuild {
            self.record_render_budgets(&desired);
            return Ok(false);
        }
        let placements = placements_for(&desired, &resolved.rules, &connected)?;
        for device in self.devices.values() {
            device.validate_crtc_allocation(&desired)?;
        }
        let previous_rules = self.effective_monitor_rules();
        let previous_handles = self.output_handles();
        match self.rebuild_to(&desired, None) {
            Ok(topology_changed) => {
                let state_changed = match self.apply_desired_output_states(&desired) {
                    Ok(changed) => changed,
                    Err(error) => {
                        if !previous_handles.is_empty()
                            && let Err(rollback) =
                                self.restore_rules(&previous_rules, &previous_handles)
                        {
                            warn!(
                                %error,
                                %rollback,
                                "output transition and bounded rollback both failed; backend is degraded"
                            );
                        }
                        return Err(error);
                    }
                };
                let position_changed = self.apply_output_placements(&placements);
                let changed = topology_changed || state_changed || position_changed;
                self.record_render_budgets(&desired);
                log_desired_state(&desired, changed);
                Ok(changed)
            }
            Err(error) => {
                if !previous_handles.is_empty()
                    && let Err(rollback) = self.restore_rules(&previous_rules, &previous_handles)
                {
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

    /// rules saved while another session owned DRM can change an output, and
    /// restoring it first would blank it twice
    pub(super) fn retire_outputs_to_rebuild(&mut self) {
        let resolved = self
            .connected_outputs_with_probe(ConnectorProbe::Force)
            .and_then(|connected| {
                resolve_desired_outputs(
                    &connected,
                    &self.requested_monitor_rules(),
                    self.panel_policy,
                )
                .map_err(NativeBackendError::from)
            });
        let desired = match resolved {
            Ok(resolved) => resolved.desired,
            Err(error) => {
                debug!(%error, "keeping every output for activation: the requested rules do not resolve");
                return;
            }
        };
        for device in self.devices.values_mut() {
            if let Err(error) =
                device.retire_outputs_to_rebuild(&desired, &mut self.retired_gamma_controls)
            {
                debug!(device_id = device.id(), %error, "keeping every output for activation");
            }
        }
    }

    pub(crate) fn validate_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<(), NativeBackendError> {
        let connected = self.connected_outputs()?;
        let resolved = resolve_desired_outputs(&connected, rules, self.panel_policy)?;
        self.reject_forced_hdr(&resolved.desired)?;
        validate_render_budgets(&resolved.desired, &self.accepted_render_budgets)?;
        placements_for(&resolved.desired, &resolved.rules, &connected)?;
        for device in self.devices.values() {
            device.validate_crtc_allocation(&resolved.desired)?;
        }
        Ok(())
    }

    fn record_render_budgets(&mut self, desired: &[DesiredOutputState]) {
        self.accepted_render_budgets = desired
            .iter()
            .filter_map(|output| {
                output
                    .max_render_time
                    .map(|budget| (output.name.clone(), budget))
            })
            .collect();
    }

    /// the debug render already owns these outputs, so a rule cannot also signal HDR there
    fn reject_forced_hdr(&self, desired: &[DesiredOutputState]) -> Result<(), OutputConfigError> {
        match desired
            .iter()
            .find(|output| output.hdr && self.forced_hdr.contains(&output.name))
        {
            Some(output) => Err(OutputConfigError::HdrDebugRender(output.name.clone())),
            None => Ok(()),
        }
    }

    /// records what the lid asks of the internal panels, reporting a change
    pub(crate) fn set_panel_policy(&mut self, policy: PanelPolicy) -> bool {
        let changed = self.panel_policy != policy;
        self.panel_policy = policy;
        changed
    }

    /// re-resolves the connected outputs against the current rules and lid
    pub(crate) fn refresh_outputs(&mut self) -> Result<bool, NativeBackendError> {
        self.reconfigure_connected_outputs(true, ConnectorProbe::Cached)
    }

    /// whether the lid kept a panel on because nothing else was left
    pub(crate) fn panels_kept_as_last_output(&self) -> bool {
        let rules = self.effective_monitor_rules();
        self.connected_outputs()
            .ok()
            .and_then(|connected| {
                resolve_desired_outputs(&connected, &rules, self.panel_policy).ok()
            })
            .is_some_and(|resolved| resolved.panels == PanelOutcome::KeptAsLastOutput)
    }

    pub(crate) fn has_runtime_monitor_rules(&self) -> bool {
        self.runtime_monitor_rules.is_some()
    }

    pub(crate) fn output_head_snapshots(
        &self,
    ) -> Result<Vec<crate::backend::OutputHeadSnapshot>, NativeBackendError> {
        let rules = self.effective_monitor_rules();
        let resolved =
            resolve_desired_outputs(&self.connected_outputs()?, &rules, self.panel_policy)?;
        let mut snapshots = Vec::new();
        for device in self.devices.values() {
            snapshots.extend(device.output_head_snapshots(
                &resolved.desired,
                &resolved.rules,
                &self.power_states,
            )?);
        }
        snapshots.sort_by(|first, second| first.name.cmp(&second.name));
        Ok(snapshots)
    }

    pub(crate) fn effective_monitor_rules(&self) -> Vec<sweets_config::MonitorRule> {
        self.recovery_monitor_rules
            .clone()
            .unwrap_or_else(|| self.requested_monitor_rules())
    }

    fn requested_monitor_rules(&self) -> Vec<sweets_config::MonitorRule> {
        self.runtime_monitor_rules.as_ref().map_or_else(
            || self.monitor_rules.clone(),
            |runtime| merge_monitor_rules(&self.monitor_rules, runtime),
        )
    }

    /// the connector whose rule asks to hold the initial selection
    pub(crate) fn startup_focus_output(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Option<String> {
        crate::backend::output_config::startup_focus_output(&self.connected_for_resolution(), rules)
    }

    /// every rule that applies to a connected output, rewritten to name it
    pub(crate) fn resolve_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Vec<sweets_config::MonitorRule> {
        crate::backend::output_config::resolve_monitor_rules(
            &self.connected_for_resolution(),
            rules,
        )
    }

    /// the connected outputs for rule resolution, empty when DRM cannot be read
    pub(crate) fn connected_for_resolution(&self) -> Vec<ConnectedOutput> {
        self.connected_outputs().unwrap_or_default()
    }

    fn connected_outputs(&self) -> Result<Vec<ConnectedOutput>, NativeBackendError> {
        self.connected_outputs_with_probe(ConnectorProbe::Cached)
    }

    fn connected_outputs_with_probe(
        &self,
        probe: ConnectorProbe,
    ) -> Result<Vec<ConnectedOutput>, NativeBackendError> {
        let mut outputs = Vec::new();
        for device in self.devices.values() {
            outputs.extend(device.connected_outputs(probe)?);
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
        let devices = &mut self.devices;
        let gamma_outputs = &mut self.gamma_outputs;
        let retired_gamma_controls = &mut self.retired_gamma_controls;
        for id in ids {
            if let Some(device) = devices.get_mut(&id) {
                changed |= device
                    .rebuild_outputs(
                        desired,
                        preserved_handles,
                        &self.power_states,
                        gamma_outputs,
                        retired_gamma_controls,
                    )
                    .inspect_err(|error| {
                        self.rebuild_retry.refused |= matches!(
                            error,
                            NativeBackendError::ConfigureOutput { source, .. }
                                if source.is_transient_queue_failure()
                        );
                    })?;
            }
        }
        self.rebuild_retry = RebuildRetry::default();
        Ok(changed)
    }

    fn restore_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
        preserved_handles: &HashMap<String, Output>,
    ) -> Result<(), NativeBackendError> {
        let connected = self.connected_outputs()?;
        let resolved = resolve_desired_outputs(&connected, rules, self.panel_policy)?;
        let placements = placements_for(&resolved.desired, &resolved.rules, &connected)?;
        self.rebuild_to(&resolved.desired, Some(preserved_handles))?;
        self.apply_desired_output_states(&resolved.desired)?;
        self.apply_output_placements(&placements);
        Ok(())
    }

    pub(super) fn reconfigure_connected_outputs(
        &mut self,
        recovery: bool,
        probe: ConnectorProbe,
    ) -> Result<bool, NativeBackendError> {
        let requested_rules = self.requested_monitor_rules();
        let connected = self.connected_outputs_with_probe(probe)?;
        // degrade over the resolved rules: one rule per output, so dropping a
        // capability for the panel that lacks it cannot reach the identical
        // panel a description rule also covers
        let baseline = resolve_monitor_rules(&connected, &requested_rules);
        let mut rules = baseline.clone();
        loop {
            match self.apply_effective_monitor_rules(&rules, false) {
                Ok(changed) => {
                    if changed {
                        log_monitor_resolution(&connected, &requested_rules);
                    }
                    self.recovery_monitor_rules = (rules != baseline).then_some(rules);
                    self.adaptive_sync_transition_failures.clear();
                    return Ok(changed);
                }
                Err(error) if recovery && !lost_session_access(&error) => {
                    if let NativeBackendError::OutputConfig(OutputConfigError::RenderTimeTooLong(
                        output,
                    )) = &error
                        && let Some(rule) = rules
                            .iter_mut()
                            .find(|rule| rule.connector() == Some(output))
                    {
                        *rule = rule.clone().with_max_render_time(None);
                        warn!(output, %error, "using immediate rendering for this monitor");
                        continue;
                    }
                    if let Some(output) = reset_unsupported_mode(&mut rules, &error) {
                        warn!(output, %error, "configured mode is unavailable; using an advertised one");
                        continue;
                    }
                    if let Some(output) = reset_overlapping_position(&mut rules, &error) {
                        warn!(output, %error, "using automatic placement for an overlapping output");
                        continue;
                    }
                    if let Some(output) = adaptive_sync_failure_output(&error)
                        && disable_adaptive_sync(&mut rules, output)
                    {
                        warn!(
                            output,
                            %error,
                            "configured adaptive sync is unavailable; retaining fixed refresh"
                        );
                        continue;
                    }
                    if let Some(output) = rgb_range_failure_output(&error)
                        && reset_rgb_range(&mut rules, output)
                    {
                        warn!(
                            output,
                            %error,
                            "configured RGB range is unavailable; retaining the automatic range"
                        );
                        continue;
                    }
                    if let Some(output) = hdr_failure_output(&error)
                        && reset_hdr(&mut rules, output)
                    {
                        warn!(output, %error, "configured HDR is unavailable; retaining SDR");
                        continue;
                    }
                    if matches!(
                        error,
                        NativeBackendError::OutputConfig(OutputConfigError::AllConnectedDisabled)
                    ) || !self.has_outputs()
                    {
                        warn!(
                            %error,
                            "configured monitor rules leave no recovery output; enabling backend defaults"
                        );
                        let resolved = resolve_desired_outputs(&connected, &[], self.panel_policy)?;
                        let desired = resolved.desired;
                        let placements = placements_for(&desired, &[], &connected)?;
                        let changed = self.rebuild_to(&desired, None)?;
                        let state_changed = self.apply_desired_output_states(&desired)?;
                        let changed =
                            self.apply_output_placements(&placements) || state_changed || changed;
                        self.accepted_render_budgets.clear();
                        self.recovery_monitor_rules = Some(Vec::new());
                        self.adaptive_sync_transition_failures.clear();
                        return Ok(changed);
                    }
                    // the outputs that do work were set up with these rules, not the rejected ones
                    if self.recovery_monitor_rules.is_none() && rules != baseline {
                        self.recovery_monitor_rules = Some(rules);
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn output_handles(&self) -> HashMap<String, Output> {
        self.devices
            .values()
            .flat_map(|device| device.outputs())
            .map(|output| (output.name().to_owned(), output.output().clone()))
            .collect()
    }

    fn apply_desired_output_states(
        &mut self,
        desired: &[DesiredOutputState],
    ) -> Result<bool, NativeBackendError> {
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
            changed |= output.apply_output_state(target).map_err(|source| {
                NativeBackendError::ConfigureOutput {
                    output: output.name().to_owned(),
                    source,
                }
            })?;
        }
        Ok(changed)
    }

    pub(crate) fn refresh_on_demand_adaptive_sync(
        &mut self,
        eligible_outputs: &[String],
    ) -> Result<bool, NativeBackendError> {
        let mut changed = false;
        let mut first_error = None;
        for output in self
            .devices
            .values_mut()
            .flat_map(super::device::NativeDrmDevice::outputs_mut)
        {
            let eligible = eligible_outputs
                .iter()
                .any(|eligible| eligible == output.name());
            let enabled = adaptive_sync_enabled(output.adaptive_sync_mode(), eligible);
            if output.adaptive_sync_enabled() == enabled
                || self
                    .adaptive_sync_transition_failures
                    .contains(output.name())
            {
                continue;
            }
            let output_name = output.name().to_owned();
            match output.apply_adaptive_sync(enabled) {
                Ok(output_changed) => {
                    if output_changed {
                        info!(
                            output = output_name,
                            adaptive_sync = enabled,
                            "updated on-demand adaptive sync"
                        );
                        changed = true;
                    }
                }
                Err(source) => {
                    self.adaptive_sync_transition_failures
                        .insert(output_name.clone());
                    first_error.get_or_insert(NativeBackendError::ConfigureOutput {
                        output: output_name,
                        source,
                    });
                }
            }
        }
        first_error.map_or(Ok(changed), Err)
    }

    pub(crate) fn has_on_demand_adaptive_sync(&self) -> bool {
        self.devices
            .values()
            .flat_map(super::device::NativeDrmDevice::outputs)
            .any(|output| output.adaptive_sync_mode() == sweets_config::AdaptiveSyncMode::OnDemand)
    }
}

fn validate_render_budgets(
    desired: &[DesiredOutputState],
    accepted: &HashMap<String, sweets_config::MaxRenderTime>,
) -> Result<(), OutputConfigError> {
    for output in desired {
        if let Some(budget) = output.max_render_time
            && accepted.get(&output.name) != Some(&budget)
            && std::time::Duration::from_millis(u64::from(budget.milliseconds()))
                > crate::frame::refresh_interval(output.mode.refresh_millihertz)
        {
            return Err(OutputConfigError::RenderTimeTooLong(output.name.clone()));
        }
    }
    Ok(())
}

fn adaptive_sync_enabled(mode: sweets_config::AdaptiveSyncMode, eligible: bool) -> bool {
    match mode {
        sweets_config::AdaptiveSyncMode::Disabled => false,
        sweets_config::AdaptiveSyncMode::Always => true,
        sweets_config::AdaptiveSyncMode::OnDemand => eligible,
    }
}

fn placements_for(
    desired: &[DesiredOutputState],
    rules: &[sweets_config::MonitorRule],
    connected: &[ConnectedOutput],
) -> Result<Vec<OutputPlacement>, crate::desktop::OutputPlacementError> {
    let inputs = desired
        .iter()
        .filter(|output| output.enabled)
        .map(|output| OutputPlacementInput::new(output.name.clone(), output.logical_size()))
        .collect();
    crate::desktop::resolve_output_placements(
        inputs,
        rules,
        connected.iter().map(ConnectedOutput::monitor_identity),
    )
}

fn merge_monitor_rules(
    configured: &[sweets_config::MonitorRule],
    runtime: &[sweets_config::MonitorRule],
) -> Vec<sweets_config::MonitorRule> {
    let mut effective = configured.to_vec();
    for rule in runtime {
        match effective
            .iter()
            .position(|configured| configured.selector() == rule.selector())
        {
            Some(index) => effective[index] = rule.clone(),
            None => effective.push(rule.clone()),
        }
    }
    effective
}

fn reset_overlapping_position<'a>(
    rules: &'a mut [sweets_config::MonitorRule],
    error: &NativeBackendError,
) -> Option<&'a str> {
    let NativeBackendError::OutputPlacement(OutputPlacementError::Overlap { first, second }) =
        error
    else {
        return None;
    };
    let conflicting = [Some(first.name()), Some(second.name())];
    let rule = rules
        .iter_mut()
        .filter(|rule| conflicting.contains(&rule.connector()) && rule.position().is_some())
        .max_by_key(|rule| {
            (
                matches!(
                    rule.position(),
                    Some(sweets_config::MonitorPosition::Relative { .. })
                ),
                rule.connector() == Some(second.name()),
            )
        })?;
    rule.clear_position();
    rule.connector()
}

/// drops the mode or refresh rate a different monitor on this connector lacks
fn reset_unsupported_mode<'a>(
    rules: &'a mut [sweets_config::MonitorRule],
    error: &NativeBackendError,
) -> Option<&'a str> {
    let (output, keep_size) = match error {
        NativeBackendError::OutputConfig(OutputConfigError::UnsupportedMode { output, .. }) => {
            (output, false)
        }
        NativeBackendError::OutputConfig(OutputConfigError::UnsupportedRefresh {
            output, ..
        }) => (output, true),
        _ => return None,
    };
    let rule = rules.iter_mut().find(|rule| {
        rule.connector() == Some(output) && (rule.mode().is_some() || rule.refresh().is_some())
    })?;
    if keep_size {
        rule.clear_refresh();
    } else {
        rule.clear_mode();
    }
    rule.connector()
}

/// a VT switch can revoke DRM mid-rebuild; that says nothing about what the
/// monitor supports, so recovery must not degrade the rules for it
pub(super) fn lost_session_access(error: &NativeBackendError) -> bool {
    matches!(
        error,
        NativeBackendError::ConfigureOutput { source, .. } if source.is_session_access_loss()
    )
}

fn adaptive_sync_failure_output(error: &NativeBackendError) -> Option<&str> {
    match error {
        NativeBackendError::OutputConfig(OutputConfigError::UnsupportedAdaptiveSync(output)) => {
            Some(output)
        }
        NativeBackendError::ConfigureOutput {
            output,
            source:
                super::error::ScanoutError::AdaptiveSync(_)
                | super::error::ScanoutError::AdaptiveSyncUnsupported,
        } => Some(output),
        _ => None,
    }
}

fn disable_adaptive_sync(rules: &mut [sweets_config::MonitorRule], output: &str) -> bool {
    let Some(index) = rules.iter().position(|rule| {
        rule.connector() == Some(output)
            && rule
                .adaptive_sync()
                .is_some_and(|mode| mode != sweets_config::AdaptiveSyncMode::Disabled)
    }) else {
        return false;
    };
    rules[index] = rules[index]
        .clone()
        .with_adaptive_sync(Some(sweets_config::AdaptiveSyncMode::Disabled));
    true
}

fn rgb_range_failure_output(error: &NativeBackendError) -> Option<&str> {
    match error {
        NativeBackendError::OutputConfig(OutputConfigError::UnsupportedRgbRange(output)) => {
            Some(output)
        }
        NativeBackendError::ConfigureOutput {
            output,
            source:
                super::error::ScanoutError::RgbRange(_)
                | super::error::ScanoutError::RgbRangeUnsupported,
        } => Some(output),
        _ => None,
    }
}

fn reset_rgb_range(rules: &mut [sweets_config::MonitorRule], output: &str) -> bool {
    let Some(index) = rules.iter().position(|rule| {
        rule.connector() == Some(output)
            && rule
                .rgb_range()
                .is_some_and(|range| range != sweets_config::RgbRange::Auto)
    }) else {
        return false;
    };
    rules[index] = rules[index]
        .clone()
        .with_rgb_range(Some(sweets_config::RgbRange::Auto));
    true
}

/// any construction failure counts: HDR adds the swapchain, gamma and connector state that could have caused it
fn hdr_failure_output(error: &NativeBackendError) -> Option<&str> {
    match error {
        NativeBackendError::OutputConfig(
            OutputConfigError::UnsupportedHdr(output) | OutputConfigError::HdrDebugRender(output),
        )
        | NativeBackendError::ConfigureOutput { output, .. } => Some(output),
        _ => None,
    }
}

fn reset_hdr(rules: &mut [sweets_config::MonitorRule], output: &str) -> bool {
    let Some(index) = rules
        .iter()
        .position(|rule| rule.connector() == Some(output) && rule.hdr() == Some(true))
    else {
        return false;
    };
    rules[index] = rules[index].clone().with_hdr(Some(false));
    true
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
                adaptive_sync_mode = ?output.adaptive_sync_mode,
                adaptive_sync = output.initial_adaptive_sync_enabled(),
                rgb_range = ?output.rgb_range,
                hdr = output.hdr,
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

#[cfg(test)]
mod tests {
    use super::{
        ConnectedOutput, NativeBackendError, OutputPlacementError, PanelPolicy,
        REBUILD_RETRY_LIMIT, RebuildRetry, adaptive_sync_enabled, disable_adaptive_sync,
        lost_session_access, merge_monitor_rules, placements_for, reset_hdr,
        reset_overlapping_position, reset_rgb_range, reset_unsupported_mode,
        resolve_desired_outputs, validate_render_budgets,
    };
    use crate::backend::output_config::{AdvertisedMode, OutputConfigError, OutputIdentity};

    fn rule(name: &str, scale_units: u16) -> sweets_config::MonitorRule {
        sweets_config::MonitorRule::new(
            name.to_owned(),
            None,
            None,
            None,
            Some(scale_units),
            None,
            None,
        )
        .unwrap_or_else(|| panic!("test monitor rule must be valid"))
    }

    #[test]
    fn a_refused_rebuild_retries_a_bounded_number_of_times_per_event() {
        let mut retry = RebuildRetry::default();
        assert!(retry.take().is_none());
        // the second round stands for a later monitor event
        for _ in 0..2 {
            for _ in 0..REBUILD_RETRY_LIMIT {
                retry.refused = true;
                assert!(retry.take().is_some());
                assert!(retry.take().is_none());
            }
            retry.refused = true;
            assert!(retry.take().is_none());
        }
    }

    #[test]
    fn only_a_previously_accepted_render_budget_can_exceed_the_mode_interval() {
        let output = ConnectedOutput {
            name: "DP-1".to_owned(),
            identity: OutputIdentity::default(),
            physical_size_mm: (0, 0),
            internal: false,
            modes: vec![AdvertisedMode {
                size: (1920, 1080),
                refresh_millihertz: 50_000,
                preferred: true,
            }],
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        };
        let budget = sweets_config::MaxRenderTime::new(20).expect("valid budget");
        let mut desired = resolve_desired_outputs(
            &[output],
            &[rule("DP-1", 120).with_max_render_time(Some(budget))],
            PanelPolicy::Unchanged,
        )
        .expect("valid mode")
        .desired;
        let mut accepted = std::collections::HashMap::new();
        assert!(validate_render_budgets(&desired, &accepted).is_ok());

        desired[0].mode.refresh_millihertz = 60_000;
        assert!(matches!(
            validate_render_budgets(&desired, &accepted),
            Err(OutputConfigError::RenderTimeTooLong(output)) if output == "DP-1"
        ));
        accepted.insert("DP-1".to_owned(), budget);
        assert!(validate_render_budgets(&desired, &accepted).is_ok());
        desired[0].max_render_time = sweets_config::MaxRenderTime::new(21);
        assert!(validate_render_budgets(&desired, &accepted).is_err());
    }

    #[test]
    fn reconnecting_a_relative_anchor_restores_configured_placement_after_overlap() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/sweets.lua"),
            br#"
                sweets.monitor("DP-1", { position = { 0, 0 } })
                sweets.monitor("DP-2", { position = { 3840, 0 } })
                sweets.monitor("DP-3", { position = { 5760, 0 } })
                sweets.monitor("DP-4", {
                    position = { right_of = { model = "Anchor" } },
                    transform = "180",
                })
            "#,
        )
        .expect("valid monitor rules");
        let requested = config.monitor_rules();
        let outputs = ["DP-1", "DP-2", "DP-3", "DP-4"].map(|name| ConnectedOutput {
            name: name.to_owned(),
            identity: OutputIdentity {
                model: matches!(name, "DP-1" | "DP-2").then(|| "Anchor".to_owned()),
                ..OutputIdentity::default()
            },
            physical_size_mm: (0, 0),
            internal: false,
            modes: vec![AdvertisedMode {
                size: (1920, 1080),
                refresh_millihertz: 60_000,
                preferred: true,
            }],
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        });
        let resolve = |connected, rules| {
            resolve_desired_outputs(connected, rules, PanelPolicy::Unchanged)
                .expect("valid desired outputs")
        };
        let initial = resolve(&outputs, requested);
        let positions = placements_for(&initial.desired, &initial.rules, &outputs)
            .expect("both anchors are connected");
        assert_eq!(positions[1].name(), "DP-4");
        assert_eq!(positions[1].location(), (1920, 0));

        let connected = &outputs[1..];
        let mut recovery = resolve(connected, requested);
        let overlap = placements_for(&recovery.desired, &recovery.rules, connected)
            .expect_err("the surviving anchor overlaps DP-3");
        assert!(matches!(overlap, OutputPlacementError::Overlap { .. }));
        assert_eq!(
            reset_overlapping_position(&mut recovery.rules, &NativeBackendError::from(overlap)),
            Some("DP-4")
        );
        let repaired = resolve(connected, &recovery.rules);
        assert_eq!(repaired.desired, recovery.desired);
        let repaired_positions = placements_for(&repaired.desired, &repaired.rules, connected)
            .expect("recovery keeps the two absolute positions and moves DP-4");
        assert_eq!(
            repaired_positions
                .iter()
                .map(|position| (position.name(), position.location()))
                .collect::<Vec<_>>(),
            [
                ("DP-2", (3840, 0)),
                ("DP-3", (5760, 0)),
                ("DP-4", (7680, 0))
            ]
        );

        let reconnected = resolve(&outputs, requested);
        assert_eq!(
            placements_for(&reconnected.desired, &reconnected.rules, &outputs)
                .expect("reconnect uses the requested positions"),
            positions
        );
    }

    #[test]
    fn runtime_output_layer_preserves_disconnected_configured_rules() {
        let configured = [rule("DP-1", 120), rule("HDMI-A-1", 180)];
        let runtime = [rule("DP-1", 150)];
        let effective = merge_monitor_rules(&configured, &runtime);

        assert_eq!(effective.len(), 2);
        assert_eq!(
            effective
                .iter()
                .find(|rule| rule.connector() == Some("DP-1"))
                .and_then(sweets_config::MonitorRule::scale)
                .and_then(sweets_config::MonitorScaleRequest::fixed)
                .map(sweets_config::MonitorScale::units),
            Some(150)
        );
        assert_eq!(
            effective
                .iter()
                .find(|rule| rule.connector() == Some("HDMI-A-1"))
                .and_then(sweets_config::MonitorRule::scale)
                .and_then(sweets_config::MonitorScaleRequest::fixed)
                .map(sweets_config::MonitorScale::units),
            Some(180)
        );
    }

    #[test]
    fn recovery_disables_only_the_failing_outputs_adaptive_sync() {
        let mut rules = [
            rule("DP-1", 150).with_adaptive_sync(Some(sweets_config::AdaptiveSyncMode::OnDemand)),
            rule("HDMI-A-1", 180).with_adaptive_sync(Some(sweets_config::AdaptiveSyncMode::Always)),
        ];

        assert!(disable_adaptive_sync(&mut rules, "DP-1"));
        assert_eq!(
            rules[0].adaptive_sync(),
            Some(sweets_config::AdaptiveSyncMode::Disabled)
        );
        assert_eq!(
            rules[0]
                .scale()
                .and_then(sweets_config::MonitorScaleRequest::fixed)
                .map(sweets_config::MonitorScale::units),
            Some(150)
        );
        assert_eq!(
            rules[1].adaptive_sync(),
            Some(sweets_config::AdaptiveSyncMode::Always)
        );
        assert!(!disable_adaptive_sync(&mut rules, "DP-1"));
        assert!(!disable_adaptive_sync(&mut rules, "DP-2"));

        let mut unspecified = [rule("DP-3", 120)];
        assert!(!disable_adaptive_sync(&mut unspecified, "DP-3"));
    }

    #[test]
    fn fallback_degradation_changes_only_one_resolved_connector() {
        let fallback = sweets_config::MonitorRule::with_selector(
            sweets_config::MonitorSelector::Fallback,
            None,
            None,
            None,
            Some(sweets_config::MonitorScaleRequest::Fixed(
                sweets_config::MonitorScale::from_units(180).expect("valid scale"),
            )),
            None,
            None,
        )
        .expect("valid fallback")
        .with_adaptive_sync(Some(sweets_config::AdaptiveSyncMode::Always))
        .with_rgb_range(Some(sweets_config::RgbRange::Full))
        .with_hdr(Some(true));
        let mut rules = [fallback.resolved_to("DP-1"), fallback.resolved_to("DP-2")];

        assert!(disable_adaptive_sync(&mut rules, "DP-1"));
        assert!(reset_rgb_range(&mut rules, "DP-1"));
        assert!(reset_hdr(&mut rules, "DP-1"));
        assert!(!reset_hdr(&mut rules, "DP-1"));
        assert_eq!(
            rules[0].adaptive_sync(),
            Some(sweets_config::AdaptiveSyncMode::Disabled)
        );
        assert_eq!(rules[0].rgb_range(), Some(sweets_config::RgbRange::Auto));
        assert_eq!(
            rules[1].adaptive_sync(),
            Some(sweets_config::AdaptiveSyncMode::Always)
        );
        assert_eq!(rules[0].hdr(), Some(false));
        assert_eq!(rules[1].rgb_range(), Some(sweets_config::RgbRange::Full));
        assert_eq!(rules[1].hdr(), Some(true));
        assert_eq!(
            fallback.selector(),
            &sweets_config::MonitorSelector::Fallback
        );
    }

    #[test]
    fn on_demand_adaptive_sync_follows_only_rendered_eligibility() {
        use sweets_config::AdaptiveSyncMode::{Always, Disabled, OnDemand};

        assert!(!adaptive_sync_enabled(Disabled, false));
        assert!(!adaptive_sync_enabled(Disabled, true));
        assert!(adaptive_sync_enabled(Always, false));
        assert!(adaptive_sync_enabled(Always, true));
        assert!(!adaptive_sync_enabled(OnDemand, false));
        assert!(adaptive_sync_enabled(OnDemand, true));
    }

    #[test]
    fn a_vt_switch_mid_rebuild_never_degrades_the_rules() {
        let configure = |kind| super::NativeBackendError::ConfigureOutput {
            output: "DP-4".to_owned(),
            source: super::super::error::ScanoutError::HdrSignalling(Box::new(
                std::io::Error::from(kind),
            )),
        };
        // the logged case: the HDR write races the VT switch and gets EACCES
        assert!(lost_session_access(&configure(
            std::io::ErrorKind::PermissionDenied
        )));
        assert!(!lost_session_access(&configure(
            std::io::ErrorKind::InvalidInput
        )));
        // the builder can hide the refusal, so the device marks what it lost
        assert!(lost_session_access(
            &super::NativeBackendError::ConfigureOutput {
                output: "DP-4".to_owned(),
                source: super::super::error::ScanoutError::SessionAccessLost(Box::new(
                    super::super::error::ScanoutError::Compositor("no supported format".into()),
                )),
            }
        ));
    }

    #[test]
    fn a_replaced_monitor_loses_only_the_mode_it_does_not_offer() {
        let config = sweets_config::load_source(
            std::path::Path::new("/test/sweets.lua"),
            br#"
                sweets.monitor("DP-1", { mode = { 2560, 1440 }, refresh_hz = 144, scale = 1.5 })
                sweets.monitor("DP-2", { mode = { 1920, 1080 }, refresh_hz = 60 })
            "#,
        )
        .expect("valid monitor rules");
        let output = |name: &str, modes: &[((i32, i32), i32)]| ConnectedOutput {
            name: name.to_owned(),
            identity: OutputIdentity::default(),
            physical_size_mm: (0, 0),
            internal: false,
            modes: modes
                .iter()
                .enumerate()
                .map(|(index, &(size, refresh_millihertz))| AdvertisedMode {
                    size,
                    refresh_millihertz,
                    preferred: index == 0,
                })
                .collect(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        };
        let recover = |first: &[((i32, i32), i32)]| {
            let connected = [
                output("DP-1", first),
                output("DP-2", &[((3840, 2160), 60_000), ((1920, 1080), 60_000)]),
            ];
            let mut rules = super::resolve_monitor_rules(&connected, config.monitor_rules());
            let mut resets = 0;
            loop {
                match resolve_desired_outputs(&connected, &rules, PanelPolicy::Unchanged) {
                    Ok(resolved) => return (resolved.desired, resets),
                    Err(error) => {
                        assert_eq!(
                            reset_unsupported_mode(&mut rules, &NativeBackendError::from(error)),
                            Some("DP-1")
                        );
                        resets += 1;
                    }
                }
            }
        };

        // without the mode, the preferred one wins over a small one at the old refresh
        let (desired, resets) = recover(&[((3840, 2160), 60_000), ((1280, 720), 144_000)]);
        assert_eq!(resets, 1);
        assert_eq!(desired[0].mode.size, (3840, 2160));
        assert!((desired[0].scale.as_f64() - 1.5).abs() < f64::EPSILON);
        assert_eq!(desired[1].mode.size, (1920, 1080));

        // without only the refresh rate, the configured size stays
        let (desired, resets) = recover(&[((3840, 2160), 60_000), ((2560, 1440), 60_000)]);
        assert_eq!(resets, 1);
        assert_eq!(desired[0].mode.size, (2560, 1440));

        let (_, resets) = recover(&[((2560, 1440), 144_000)]);
        assert_eq!(resets, 0);
        let unrelated =
            NativeBackendError::OutputConfig(OutputConfigError::NoModes("DP-1".to_owned()));
        assert!(reset_unsupported_mode(&mut config.monitor_rules().to_vec(), &unrelated).is_none());
    }
}
