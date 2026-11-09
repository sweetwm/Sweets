mod animation_shader;
mod diagnostics;
mod headless;
mod mode;
mod native;
mod nested;
pub(crate) mod output_config;
pub(crate) mod test_lid;

use std::{error::Error, fmt, io};

use smithay::{
    backend::allocator::dmabuf::Dmabuf,
    backend::renderer::gles::GlesMapping,
    input::keyboard::LedState,
    output::Output,
    utils::{Logical, Size},
    wayland::dmabuf::DmabufFeedback,
};

use crate::desktop::{
    OutputPlacement, OutputPlacementError, OutputPlacementInput, resolve_output_placements,
};
use crate::{
    capture::{CaptureBuffer, CaptureDmaConfig, CaptureOutcome, CaptureTarget},
    rendering::{CaptureRenderError, CursorSnapshot},
    shell::SceneElement,
};

pub(crate) use headless::HeadlessBackend;
pub(crate) use mode::{BackendMode, headless_output_specs};
pub(crate) use native::RetiredDrmDevice;
pub(crate) use native::{
    NativeBackend, NativeBackendError, NativeDrmSource, NativeRenderStatus, NativeSources,
};
pub(crate) use nested::NestedBackend;
pub(crate) use output_config::{AdvertisedMode, OutputConfigError, OutputHeadSnapshot};

#[derive(Debug)]
pub(crate) enum BackendOutputConfigError {
    Native(NativeBackendError),
    Placement(OutputPlacementError),
    Policy(OutputConfigError),
    Unsupported(&'static str),
}

impl fmt::Display for BackendOutputConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(error) => error.fmt(formatter),
            Self::Placement(error) => error.fmt(formatter),
            Self::Policy(error) => error.fmt(formatter),
            Self::Unsupported(message) => formatter.write_str(message),
        }
    }
}

impl Error for BackendOutputConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Native(error) => Some(error),
            Self::Placement(error) => Some(error),
            Self::Policy(error) => Some(error),
            Self::Unsupported(_) => None,
        }
    }
}

#[derive(Debug)]
pub(crate) enum BackendOutputPowerError {
    Native(NativeBackendError),
    UnknownOutput(String),
}

#[derive(Debug)]
pub(crate) enum BackendGammaError {
    Native(io::Error),
    UnknownOutput(String),
    Unsupported(String),
    InvalidRamp(String),
    Inactive,
}

impl fmt::Display for BackendGammaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(error) => write!(formatter, "DRM gamma operation failed: {error}"),
            Self::UnknownOutput(output) => write!(formatter, "unknown output `{output}`"),
            Self::Unsupported(output) => {
                write!(formatter, "output `{output}` has no hardware gamma table")
            }
            Self::InvalidRamp(output) => {
                write!(
                    formatter,
                    "gamma table has the wrong size for output `{output}`"
                )
            }
            Self::Inactive => write!(formatter, "native DRM session is inactive"),
        }
    }
}

impl Error for BackendGammaError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Native(error) => Some(error),
            _ => None,
        }
    }
}

impl fmt::Display for BackendOutputPowerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native(error) => error.fmt(formatter),
            Self::UnknownOutput(output) => write!(formatter, "unknown output `{output}`"),
        }
    }
}

impl Error for BackendOutputPowerError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Native(error) => Some(error),
            Self::UnknownOutput(_) => None,
        }
    }
}

pub(crate) enum Backend {
    Nested(Box<NestedBackend>),
    Native(Box<NativeBackend>),
    Headless(Box<HeadlessBackend>),
}

impl Backend {
    pub(crate) fn graphics_info(&self) -> (Vec<sweets_ipc::GraphicsInfo>, bool) {
        match self {
            Self::Native(backend) => backend.graphics_info(),
            Self::Nested(backend) => (vec![backend.graphics_info.clone()], false),
            Self::Headless(backend) => (vec![backend.graphics_info.clone()], false),
        }
    }
    /// collects pending client-buffer copy completions
    pub(crate) fn take_retained_copy_fences(&self) -> Vec<crate::rendering::RetainedCopyFence> {
        match self {
            Self::Nested(backend) => backend.take_retained_copy_fences(),
            Self::Headless(backend) => backend.take_retained_copy_fences(),
            Self::Native(backend) => backend.take_retained_copy_fences(),
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Nested(_) => "nested",
            Self::Headless(_) => "headless",
            Self::Native(_) => "native",
        }
    }

    pub(crate) fn input_snapshot(&self, id: &str) -> Option<sweets_ipc::InputSnapshot> {
        match self {
            Self::Nested(_) => None,
            Self::Native(backend) => backend.input_snapshot(id),
            Self::Headless(_) => None,
        }
    }

    pub(crate) fn rendering_active(&self) -> bool {
        match self {
            Self::Nested(_) => true,
            Self::Native(backend) => backend.rendering_active(),
            Self::Headless(_) => true,
        }
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        match self {
            Self::Nested(backend) => backend.elapsed(),
            Self::Native(backend) => backend.elapsed(),
            Self::Headless(backend) => backend.elapsed(),
        }
    }

    pub(crate) fn input_snapshots(&self) -> Vec<sweets_ipc::InputSnapshot> {
        match self {
            Self::Nested(_) => Vec::new(),
            Self::Native(backend) => backend.input_snapshots(),
            Self::Headless(_) => Vec::new(),
        }
    }

    pub(crate) fn finish_switch_initialization(&mut self) -> Vec<sweets_config::SwitchTrigger> {
        match self {
            Self::Native(backend) => backend.finish_switch_initialization(),
            Self::Nested(_) | Self::Headless(_) => Vec::new(),
        }
    }

    pub(crate) fn nested_mut(&mut self) -> Option<&mut NestedBackend> {
        match self {
            Self::Nested(backend) => Some(backend),
            Self::Native(_) => None,
            Self::Headless(_) => None,
        }
    }

    pub(crate) fn native_mut(&mut self) -> Option<&mut NativeBackend> {
        match self {
            Self::Nested(_) => None,
            Self::Native(backend) => Some(backend),
            Self::Headless(_) => None,
        }
    }

    pub(crate) fn request_redraw(&self) {
        if let Self::Nested(backend) = self {
            backend.request_redraw();
        }
    }

    pub(crate) fn invalidate_scene_resources(&mut self) {
        match self {
            Self::Nested(backend) => backend.invalidate_scene_resources(),
            Self::Native(backend) => backend.invalidate_scene_resources(),
            Self::Headless(backend) => backend.invalidate_scene_resources(),
        }
    }

    pub(crate) fn set_output_power(
        &mut self,
        output_name: &str,
        powered: bool,
    ) -> Result<bool, BackendOutputPowerError> {
        match self {
            Self::Nested(backend) => backend
                .set_output_power(output_name, powered)
                .ok_or_else(|| BackendOutputPowerError::UnknownOutput(output_name.to_owned())),
            Self::Headless(backend) => backend
                .set_output_power(output_name, powered)
                .ok_or_else(|| BackendOutputPowerError::UnknownOutput(output_name.to_owned())),
            Self::Native(backend) => backend
                .set_output_power(output_name, powered)
                .map_err(BackendOutputPowerError::Native),
        }
    }

    pub(crate) fn set_background(&mut self, background: sweets_config::Background) {
        match self {
            Self::Nested(backend) => backend.set_background(background),
            Self::Headless(backend) => backend.set_background(background),
            Self::Native(backend) => backend.set_background(background),
        }
    }

    pub(crate) fn set_background_artwork(
        &mut self,
        artwork: Option<crate::config::artwork::Artwork>,
    ) {
        match self {
            Self::Nested(backend) => backend.set_background_artwork(artwork),
            Self::Headless(backend) => backend.set_background_artwork(artwork),
            Self::Native(backend) => backend.set_background_artwork(artwork),
        }
    }

    pub(crate) fn replace_input_config(&mut self, config: &sweets_config::InputConfig) {
        if let Self::Native(backend) = self {
            backend.replace_input_config(config);
        }
    }

    /// returns whether a live native renderer adopted a new plane veto
    pub(crate) fn replace_native_render_config(
        &mut self,
        config: sweets_config::NativeRenderConfig,
    ) -> bool {
        match self {
            Self::Native(backend) => backend.replace_render_config(config),
            Self::Nested(_) | Self::Headless(_) => false,
        }
    }

    pub(crate) fn update_keyboard_leds(&mut self, leds: LedState) {
        if let Self::Native(backend) = self {
            backend.update_keyboard_leds(leds);
        }
    }

    pub(crate) fn clear_input_overrides(&mut self) {
        if let Self::Native(backend) = self {
            backend.clear_input_overrides();
        }
    }

    /// only the native backend owns libinput devices to toggle
    pub(crate) fn toggle_input(&mut self, selector: &sweets_config::InputSelector) {
        match self {
            Self::Native(backend) => backend.toggle_input(selector),
            Self::Nested(_) | Self::Headless(_) => tracing::debug!(
                selector = selector.as_str(),
                "toggle_input has no devices on this backend"
            ),
        }
    }

    pub(crate) fn shm_formats(
        &mut self,
    ) -> Vec<smithay::reexports::wayland_server::protocol::wl_shm::Format> {
        match self {
            Self::Nested(backend) => backend.shm_formats(),
            Self::Headless(backend) => backend.shm_formats(),
            Self::Native(backend) => backend.shm_formats(),
        }
    }

    pub(crate) fn dmabuf_feedback(&mut self) -> Option<DmabufFeedback> {
        match self {
            Self::Nested(backend) => backend.dmabuf_feedback(),
            Self::Headless(backend) => backend.dmabuf_feedback(),
            Self::Native(backend) => backend.dmabuf_feedback(),
        }
    }

    pub(crate) fn explicit_sync_device(&self) -> Option<(u64, smithay::backend::drm::DrmDeviceFd)> {
        match self {
            Self::Nested(_) => None,
            Self::Native(backend) => backend.explicit_sync_device(),
            Self::Headless(_) => None,
        }
    }

    pub(crate) fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self {
            Self::Nested(backend) => backend.import_dmabuf(dmabuf),
            Self::Headless(backend) => backend.import_dmabuf(dmabuf),
            Self::Native(backend) => backend.import_dmabuf(dmabuf),
        }
    }

    pub(crate) fn resolve_output_placements(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<Vec<OutputPlacement>, OutputPlacementError> {
        let inputs = match self {
            Self::Nested(backend) => backend.placement_inputs(),
            Self::Headless(backend) => return backend.monitor_placements(rules),
            Self::Native(backend) => backend.placement_inputs(),
        };
        resolve_output_placements(inputs, rules)
    }

    pub(crate) fn apply_output_placements(&mut self, placements: &[OutputPlacement]) -> bool {
        match self {
            Self::Nested(backend) => backend.apply_output_placements(placements),
            Self::Headless(backend) => backend.apply_output_placements(placements),
            Self::Native(backend) => backend.apply_output_placements(placements),
        }
    }

    pub(crate) fn apply_monitor_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<bool, BackendOutputConfigError> {
        match self {
            Self::Headless(backend) => backend.apply_monitor_transforms(rules, false),
            Self::Nested(backend) => {
                let changed = apply_nested_monitor_rules(backend, rules)?;
                backend.set_runtime_monitor_override(false);
                Ok(changed)
            }
            Self::Native(backend) => backend
                .apply_monitor_rules(rules)
                .map_err(BackendOutputConfigError::Native),
        }
    }

    pub(crate) fn validate_runtime_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<(), BackendOutputConfigError> {
        if let Self::Headless(backend) = self {
            backend.validate_runtime_rules(rules)?;
        }
        self.validate_monitor_rules(rules)
    }

    pub(crate) fn current_monitor_rules(
        &self,
        configured: &[sweets_config::MonitorRule],
    ) -> Vec<sweets_config::MonitorRule> {
        match self {
            Self::Native(backend) => backend.effective_monitor_rules(),
            _ => configured.to_vec(),
        }
    }

    pub(crate) fn apply_runtime_monitor_rules(
        &mut self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<bool, BackendOutputConfigError> {
        match self {
            Self::Headless(backend) => backend.apply_monitor_transforms(rules, true),
            Self::Nested(backend) => {
                let changed = apply_nested_monitor_rules(backend, rules)?;
                backend.set_runtime_monitor_override(true);
                Ok(changed)
            }
            Self::Native(backend) => backend
                .apply_runtime_monitor_rules(rules)
                .map_err(BackendOutputConfigError::Native),
        }
    }

    /// whether any lid this session has is shut, None when there is no lid
    pub(crate) fn lid_is_closed(&self) -> Option<bool> {
        match self {
            Self::Nested(_) | Self::Headless(_) => None,
            Self::Native(backend) => backend.lid_is_closed(),
        }
    }

    /// records what the lid asks of the internal panels, reporting a change
    pub(crate) fn set_panel_policy(&mut self, policy: output_config::PanelPolicy) -> bool {
        match self {
            Self::Nested(_) => false,
            Self::Headless(backend) => backend.set_panel_policy(policy),
            Self::Native(backend) => backend.set_panel_policy(policy),
        }
    }

    /// re-resolves the outputs after the lid policy changed
    pub(crate) fn refresh_panel_outputs(&mut self) -> Result<(), BackendOutputConfigError> {
        match self {
            Self::Nested(_) => Ok(()),
            Self::Headless(backend) => {
                backend.refresh_panel_outputs();
                Ok(())
            }
            Self::Native(backend) => backend
                .refresh_outputs()
                .map(|_| ())
                .map_err(BackendOutputConfigError::Native),
        }
    }

    /// whether the lid kept a panel on because nothing else was left
    pub(crate) fn panels_kept_as_last_output(&self) -> bool {
        match self {
            Self::Nested(_) => false,
            Self::Headless(backend) => backend.panels_kept_as_last_output(),
            Self::Native(backend) => backend.panels_kept_as_last_output(),
        }
    }

    pub(crate) fn has_runtime_monitor_override(&self) -> bool {
        match self {
            Self::Nested(backend) => backend.has_runtime_monitor_override(),
            Self::Headless(backend) => backend.has_runtime_monitor_override(),
            Self::Native(backend) => backend.has_runtime_monitor_rules(),
        }
    }

    pub(crate) fn validate_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Result<(), BackendOutputConfigError> {
        match self {
            Self::Headless(backend) => backend
                .monitor_placements(rules)
                .map(|_| ())
                .map_err(BackendOutputConfigError::Placement),
            Self::Nested(backend) => nested_monitor_candidate(backend, rules).map(|_| ()),
            Self::Native(backend) => backend
                .validate_monitor_rules(rules)
                .map_err(BackendOutputConfigError::Native),
        }
    }

    /// every rule that applies to a connected output, rewritten to name it
    pub(crate) fn resolve_monitor_rules(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Vec<sweets_config::MonitorRule> {
        output_config::resolve_monitor_rules(&self.connected_for_resolution(), rules)
    }

    /// the connector whose rule asks to hold the initial selection
    pub(crate) fn startup_focus_output(
        &self,
        rules: &[sweets_config::MonitorRule],
    ) -> Option<String> {
        output_config::startup_focus_output(&self.connected_for_resolution(), rules)
    }

    /// connected outputs as monitor rule resolution sees them
    pub(crate) fn connected_for_resolution(&self) -> Vec<output_config::ConnectedOutput> {
        let bare = |name: String| output_config::ConnectedOutput {
            name,
            identity: output_config::OutputIdentity::default(),
            internal: false,
            physical_size_mm: (0, 0),
            modes: Vec::new(),
            adaptive_sync_supported: false,
            rgb_range_supported: false,
            hdr_supported: false,
        };
        match self {
            Self::Native(backend) => backend.connected_for_resolution(),
            Self::Nested(backend) => vec![bare(backend.output().name())],
            Self::Headless(backend) => backend.connected_for_resolution(),
        }
    }

    pub(crate) fn log_policy_selector_resolutions(
        &self,
        workspace_rules: &[sweets_config::WorkspaceRule],
        window_rules: &[sweets_config::WindowRule],
    ) {
        let mut outputs = self.connected_for_resolution();
        outputs.sort_by(|left, right| left.name.cmp(&right.name));
        let report = |kind: &str, number: usize, selector: &sweets_config::MonitorSelector| {
            let matched = outputs
                .iter()
                .find(|output| selector.matches(&output.monitor_identity()));
            match matched {
                Some(output) => tracing::info!(
                    kind,
                    number,
                    ?selector,
                    output = output.name,
                    "policy monitor selector resolved"
                ),
                None => tracing::warn!(
                    kind,
                    number,
                    ?selector,
                    "policy monitor selector matches no connected output"
                ),
            }
        };
        self.log_workspace_preference_resolutions(workspace_rules, &outputs);
        for (index, rule) in window_rules.iter().enumerate() {
            if let Some(selector) = rule.policy().monitor() {
                report("window_rule", index + 1, selector);
            }
        }
    }

    fn log_workspace_preference_resolutions(
        &self,
        rules: &[sweets_config::WorkspaceRule],
        connected: &[output_config::ConnectedOutput],
    ) {
        let active = self.outputs();
        for rule in rules.iter().filter(|rule| !rule.monitors().is_empty()) {
            let output = sweets_config::resolve_monitor_preference(
                rule.monitors(),
                connected
                    .iter()
                    .filter(|output| {
                        active
                            .iter()
                            .any(|(active, _)| active.name() == output.name)
                    })
                    .map(|output| output.monitor_identity()),
            );
            match output {
                Some(output) => tracing::info!(
                    number = rule.number(), monitors = ?rule.monitors(), output,
                    "workspace monitor preference resolved"
                ),
                None => tracing::warn!(
                    number = rule.number(), monitors = ?rule.monitors(),
                    "workspace monitor preference matches no active output"
                ),
            }
        }
    }

    pub(crate) fn outputs(&self) -> Vec<(Output, Size<i32, Logical>)> {
        match self {
            Self::Headless(backend) => backend.outputs(),
            Self::Nested(backend) => {
                vec![(backend.output().clone(), backend.logical_size())]
            }
            Self::Native(backend) => backend.outputs(),
        }
    }

    pub(crate) fn output_power_states(&self) -> Vec<(String, bool)> {
        match self {
            Self::Headless(backend) => backend.output_power_states(),
            Self::Nested(backend) => vec![(backend.output().name(), backend.is_powered())],
            Self::Native(backend) => backend.output_power_states(),
        }
    }

    pub(crate) fn output_head_snapshots(
        &self,
    ) -> Result<Vec<OutputHeadSnapshot>, BackendOutputConfigError> {
        match self {
            Self::Headless(backend) => Ok(backend.output_head_snapshots()),
            Self::Nested(backend) => Ok(vec![backend.output_head_snapshot()]),
            Self::Native(backend) => backend
                .output_head_snapshots()
                .map_err(BackendOutputConfigError::Native),
        }
    }

    pub(crate) fn refresh_on_demand_adaptive_sync(
        &mut self,
        eligible_outputs: &[String],
    ) -> Result<bool, BackendOutputConfigError> {
        match self {
            Self::Nested(_) | Self::Headless(_) => Ok(false),
            Self::Native(backend) => backend
                .refresh_on_demand_adaptive_sync(eligible_outputs)
                .map_err(BackendOutputConfigError::Native),
        }
    }

    pub(crate) fn has_on_demand_adaptive_sync(&self) -> bool {
        match self {
            Self::Nested(_) => false,
            Self::Native(backend) => backend.has_on_demand_adaptive_sync(),
            Self::Headless(_) => false,
        }
    }

    pub(crate) fn set_gamma(
        &mut self,
        output_name: &str,
        ramp: Option<Vec<u16>>,
    ) -> Result<(), BackendGammaError> {
        match self {
            Self::Nested(_) => Err(BackendGammaError::Unsupported(output_name.to_owned())),
            Self::Headless(_) => Err(BackendGammaError::Unsupported(output_name.to_owned())),
            Self::Native(backend) => backend.set_gamma(output_name, ramp),
        }
    }

    pub(crate) fn take_retired_gamma_controls(&mut self) -> Vec<String> {
        match self {
            Self::Nested(_) => Vec::new(),
            Self::Native(backend) => backend.take_retired_gamma_controls(),
            Self::Headless(_) => Vec::new(),
        }
    }

    pub(crate) fn capture_dma_configs(&mut self) -> Vec<(String, CaptureDmaConfig)> {
        match self {
            Self::Headless(backend) => backend.capture_dma_configs(),
            Self::Nested(backend) => backend
                .capture_dma_config()
                .map(|config| vec![(backend.output().name(), config)])
                .unwrap_or_default(),
            Self::Native(backend) => backend.capture_dma_configs(),
        }
    }

    pub(crate) fn capture(
        &mut self,
        scene: &[SceneElement],
        cursor: &CursorSnapshot,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        damage_tracker: Option<&mut smithay::backend::renderer::damage::OutputDamageTracker>,
        reuse_display_frame: bool,
    ) -> Result<Option<CaptureOutcome>, CaptureRenderError> {
        match self {
            Self::Headless(backend) => backend
                .capture(scene, cursor, target, buffer, damage_tracker)
                .map(Some),
            Self::Nested(backend) if backend.output().name() == target.output_name => backend
                .capture(scene, cursor, target, buffer, damage_tracker)
                .map(Some),
            Self::Nested(_) => Ok(None),
            Self::Native(backend) => backend.capture(
                scene,
                cursor,
                target,
                buffer,
                damage_tracker,
                reuse_display_frame,
            ),
        }
    }

    pub(crate) fn finish_capture_readback(
        &mut self,
        target: &CaptureTarget,
        buffer: &CaptureBuffer,
        mapping: &GlesMapping,
        range: std::ops::Range<usize>,
    ) -> Result<bool, CaptureRenderError> {
        match self {
            Self::Headless(backend) => backend
                .finish_capture_readback(target, buffer, mapping, range)
                .map(|()| true),
            Self::Nested(backend) if backend.output().name() == target.output_name => backend
                .finish_capture_readback(target, buffer, mapping, range)
                .map(|()| true),
            Self::Nested(_) => Ok(false),
            Self::Native(backend) => {
                backend.finish_capture_readback(target, buffer, mapping, range)
            }
        }
    }
}

fn apply_nested_monitor_rules(
    backend: &mut NestedBackend,
    rules: &[sweets_config::MonitorRule],
) -> Result<bool, BackendOutputConfigError> {
    let (desired, placements) = nested_monitor_candidate(backend, rules)?;
    let state_changed = desired
        .first()
        .is_some_and(|desired| backend.apply_output_state(desired));
    let changed = backend.apply_output_placements(&placements) || state_changed;
    if changed {
        log_nested_monitor_resolution(backend, rules);
    }
    Ok(changed)
}

/// a nested output has no EDID, so a description rule can only ever miss here,
/// saying so is the whole point of the resolution log
fn log_nested_monitor_resolution(backend: &NestedBackend, rules: &[sweets_config::MonitorRule]) {
    let connected = [output_config::ConnectedOutput {
        name: backend.output().name(),
        identity: output_config::OutputIdentity::default(),
        internal: false,
        physical_size_mm: (0, 0),
        modes: Vec::new(),
        adaptive_sync_supported: false,
        rgb_range_supported: false,
        hdr_supported: false,
    }];
    output_config::log_monitor_resolution(&connected, rules);
}

fn nested_monitor_candidate(
    backend: &NestedBackend,
    rules: &[sweets_config::MonitorRule],
) -> Result<(Vec<output_config::DesiredOutputState>, Vec<OutputPlacement>), BackendOutputConfigError>
{
    let mode = backend
        .output()
        .current_mode()
        .unwrap_or(smithay::output::Mode {
            size: backend.physical_size(),
            refresh: 60_000,
        });
    let connected = [output_config::ConnectedOutput {
        name: backend.output().name(),
        // a nested or headless output has no monitor behind it, so only a
        // connector rule can ever name one and `scale = "auto"` stays at 1
        identity: output_config::OutputIdentity::default(),
        internal: false,
        physical_size_mm: (0, 0),
        modes: vec![output_config::AdvertisedMode {
            size: (mode.size.w, mode.size.h),
            refresh_millihertz: mode.refresh,
            preferred: true,
        }],
        adaptive_sync_supported: false,
        rgb_range_supported: false,
        hdr_supported: false,
    }];
    // a nested output is never internal, so the lid policy cannot reach it
    let resolved = output_config::resolve_desired_outputs(
        &connected,
        rules,
        output_config::PanelPolicy::Unchanged,
    )
    .map_err(BackendOutputConfigError::Policy)?;
    let inputs = resolved
        .desired
        .iter()
        .filter(|output| output.enabled)
        .map(|output| OutputPlacementInput::new(output.name.clone(), output.logical_size()))
        .collect();
    let placements = resolve_output_placements(inputs, &resolved.rules)
        .map_err(BackendOutputConfigError::Placement)?;
    Ok((resolved.desired, placements))
}
