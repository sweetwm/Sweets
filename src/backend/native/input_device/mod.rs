mod acceleration;
mod settings;
mod snapshot;

use std::path::PathBuf;

use smithay::{
    backend::input::Device as SmithayDevice, input::keyboard::LedState, reexports::input::Device,
};
use sweets_config::ScrollFactor;
use tracing::{debug, info};

use self::snapshot::{DeviceCapabilities, EffectiveSettings};
use super::{
    input::InputOverrides,
    switch::{SwitchStateTracker, SwitchStates, SwitchUpdate},
};

#[derive(Debug)]
pub(super) struct NativeInputDevice {
    device: Device,
    pub(super) id: String,
    name: String,
    syspath: Option<PathBuf>,
    capabilities: DeviceCapabilities,
    touchpad: bool,
    matched_selectors: Vec<String>,
    supported_settings: Vec<&'static str>,
    effective: EffectiveSettings,
    curves: [Option<sweets_config::AccelCurve>; 2],
    scroll_factor: ScrollFactor,
    unsupported_settings: Vec<&'static str>,
    warnings: Vec<String>,
    switch_states: SwitchStateTracker,
}

impl NativeInputDevice {
    /// retained holds this device's switch states from before libinput
    /// removed it, a change made meanwhile is still seen as one
    pub(super) fn new(
        mut device: Device,
        config: &sweets_config::InputConfig,
        overrides: &InputOverrides,
        leds: LedState,
        retained: Option<SwitchStates>,
    ) -> Self {
        let capabilities = DeviceCapabilities::from_device(&device);
        if capabilities.keyboard {
            device.led_update(leds.into());
        }
        let touchpad = capabilities.pointer && device.config_tap_finger_count() > 0;
        let mut record = Self {
            id: SmithayDevice::id(&device),
            name: SmithayDevice::name(&device),
            syspath: SmithayDevice::syspath(&device),
            capabilities,
            touchpad,
            matched_selectors: Vec::new(),
            supported_settings: Vec::new(),
            effective: EffectiveSettings::default(),
            curves: [None, None],
            scroll_factor: ScrollFactor::DEFAULT,
            unsupported_settings: Vec::new(),
            warnings: Vec::new(),
            switch_states: retained.map_or_else(
                SwitchStateTracker::initializing,
                SwitchStateTracker::resumed,
            ),
            device,
        };
        record.apply_config(config, overrides);
        record.log("discovered");
        record
    }

    pub(super) fn update_leds(&mut self, leds: LedState) {
        if self.capabilities.keyboard {
            self.device.led_update(leds.into());
        }
    }

    pub(super) fn switches_are_initializing(&self) -> bool {
        self.switch_states.is_initializing()
    }

    pub(super) fn finish_switch_initialization(
        &mut self,
    ) -> Vec<(sweets_ipc::SwitchKind, sweets_ipc::SwitchState)> {
        self.switch_states.finish_initialization()
    }

    /// what this device last reported about the lid, if it has one
    pub(super) fn lid_state(&self) -> Option<sweets_ipc::SwitchState> {
        self.capabilities.switch.then(|| self.switch_states.lid())?
    }

    /// last known switch states, worth keeping only if this device has any
    pub(super) fn retained_switch_states(&self) -> Option<(PathBuf, SwitchStates)> {
        let states = self.switch_states.states();
        if !self.capabilities.switch || states.is_empty() {
            return None;
        }
        Some((self.syspath.clone()?, states))
    }

    pub(super) fn record_switch_state(
        &mut self,
        kind: sweets_ipc::SwitchKind,
        state: sweets_ipc::SwitchState,
    ) -> Option<SwitchUpdate> {
        self.capabilities
            .switch
            .then(|| self.switch_states.update(kind, state))
    }

    pub(super) fn apply_config(
        &mut self,
        config: &sweets_config::InputConfig,
        overrides: &InputOverrides,
    ) {
        self.matched_selectors.clear();
        self.supported_settings.clear();
        self.unsupported_settings.clear();
        self.warnings.clear();
        self.scroll_factor = ScrollFactor::DEFAULT;
        if !self.capabilities.pointer {
            return;
        }

        let resolved = config.resolve(&self.name, true, self.touchpad);
        self.matched_selectors.extend(
            resolved
                .matched_selectors()
                .iter()
                .map(|selector| selector.as_str().to_owned()),
        );
        let forced = overrides.resolve(&self.name, self.touchpad);
        self.apply_settings(&resolved.settings(), forced);
        self.effective = EffectiveSettings::read(
            &self.device,
            self.touchpad,
            self.scroll_factor,
            &self.curves,
        );

        debug!(
            id = self.id,
            name = self.name,
            touchpad = self.touchpad,
            matched_selectors = ?self.matched_selectors,
            supported_settings = ?self.supported_settings,
            effective = ?self.effective,
            forced_enabled = ?forced,
            unsupported_settings = ?self.unsupported_settings,
            application_warnings = ?self.warnings,
            "resolved native input device configuration"
        );
    }

    /// whether this device is one a selector names
    pub(super) fn matches(&self, selector: &sweets_config::InputSelector) -> bool {
        self.capabilities.pointer && selector.matches(&self.name, true, self.touchpad)
    }

    pub(super) fn effective_enabled(&self) -> Option<sweets_ipc::InputEnabled> {
        self.effective.enabled()
    }

    /// what the configuration and any live override resolve to, which is what
    /// a toggle flips rather than libinput's own view
    pub(super) fn resolved_enabled(
        &self,
        config: &sweets_config::InputConfig,
        overrides: &InputOverrides,
    ) -> sweets_config::InputEnabled {
        overrides
            .resolve(&self.name, self.touchpad)
            .map(sweets_config::InputEnabled::from)
            .or_else(|| {
                config
                    .resolve(&self.name, true, self.touchpad)
                    .settings()
                    .enabled()
            })
            .unwrap_or(sweets_config::InputEnabled::Enabled)
    }

    pub(super) fn device(&self) -> &Device {
        &self.device
    }

    pub(super) fn scroll_factor(&self) -> ScrollFactor {
        self.scroll_factor
    }

    pub(super) fn log(&self, action: &'static str) {
        let capabilities = self.capabilities.names();
        info!(
            action,
            id = self.id,
            name = self.name,
            syspath = ?self.syspath,
            ?capabilities,
            touchpad = self.touchpad,
            "native input device"
        );
    }

    pub(super) fn ipc_snapshot(&self) -> sweets_ipc::InputSnapshot {
        sweets_ipc::InputSnapshot {
            id: sweets_ipc::InputId(bounded(&self.id)),
            name: bounded(&self.name),
            syspath: self
                .syspath
                .as_ref()
                .map(|path| bounded(&path.to_string_lossy())),
            capabilities: sweets_ipc::InputCapabilities {
                keyboard: self.capabilities.keyboard,
                pointer: self.capabilities.pointer,
                touch: self.capabilities.touch,
                tablet_tool: self.capabilities.tablet_tool,
                tablet_pad: self.capabilities.tablet_pad,
                gesture: self.capabilities.gesture,
                switch: self.capabilities.switch,
            },
            touchpad: self.touchpad,
            switches: self.switch_states.snapshots(),
            matched_selectors: self
                .matched_selectors
                .iter()
                .map(|value| bounded(value))
                .collect(),
            supported_settings: self
                .supported_settings
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            effective: self.effective.ipc(),
            unsupported_settings: self
                .unsupported_settings
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            warnings: self.warnings.iter().map(|value| bounded(value)).collect(),
        }
    }
}

fn bounded(value: &str) -> String {
    let mut end = value.len().min(sweets_ipc::MAX_STRING_BYTES);
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    value[..end].to_owned()
}
