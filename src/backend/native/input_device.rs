mod snapshot;

use std::path::PathBuf;

use smithay::{
    backend::input::Device as SmithayDevice,
    input::keyboard::LedState,
    reexports::input::{Device, DeviceConfigError, DeviceConfigResult, DragLockState},
};
use tracing::{debug, info, warn};

use self::snapshot::{DeviceCapabilities, EffectiveSettings, libinput_profile};
use super::switch::{SwitchStateTracker, SwitchUpdate};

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
    unsupported_settings: Vec<&'static str>,
    warnings: Vec<String>,
    switch_states: SwitchStateTracker,
}

impl NativeInputDevice {
    pub(super) fn new(
        mut device: Device,
        config: &sweets_config::InputConfig,
        leds: LedState,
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
            unsupported_settings: Vec::new(),
            warnings: Vec::new(),
            switch_states: SwitchStateTracker::initializing(),
            device,
        };
        record.apply_config(config);
        record.log("discovered");
        record
    }

    pub(super) fn update_leds(&mut self, leds: LedState) {
        if self.capabilities.keyboard {
            self.device.led_update(leds.into());
        }
    }

    pub(super) fn finish_switch_initialization(&mut self) {
        self.switch_states.finish_initialization();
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

    pub(super) fn apply_config(&mut self, config: &sweets_config::InputConfig) {
        self.matched_selectors.clear();
        self.supported_settings.clear();
        self.unsupported_settings.clear();
        self.warnings.clear();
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
        let settings = resolved.settings();

        self.apply_tapping(settings);
        self.apply_boolean_settings(settings);
        self.apply_acceleration(settings);
        self.effective = EffectiveSettings::read(&self.device, self.touchpad);

        debug!(
            id = self.id,
            name = self.name,
            touchpad = self.touchpad,
            matched_selectors = ?self.matched_selectors,
            supported_settings = ?self.supported_settings,
            tap = ?self.effective.tap,
            tap_drag = ?self.effective.tap_drag,
            tap_drag_lock = ?self.effective.tap_drag_lock,
            natural_scroll = ?self.effective.natural_scroll,
            left_handed = ?self.effective.left_handed,
            middle_emulation = ?self.effective.middle_emulation,
            disable_while_typing = ?self.effective.disable_while_typing,
            accel_speed = ?self.effective.accel_speed,
            accel_profile = ?self.effective.accel_profile,
            unsupported_settings = ?self.unsupported_settings,
            application_warnings = ?self.warnings,
            "resolved native input device configuration"
        );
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
            effective: sweets_ipc::InputSettings {
                tap: self.effective.tap,
                tap_drag: self.effective.tap_drag,
                tap_drag_lock: self.effective.tap_drag_lock,
                natural_scroll: self.effective.natural_scroll,
                left_handed: self.effective.left_handed,
                middle_emulation: self.effective.middle_emulation,
                disable_while_typing: self.effective.disable_while_typing,
                accel_speed: self.effective.accel_speed,
                accel_profile: self.effective.accel_profile.map(|profile| match profile {
                    sweets_config::AccelProfile::Adaptive => sweets_ipc::AccelProfile::Adaptive,
                    sweets_config::AccelProfile::Flat => sweets_ipc::AccelProfile::Flat,
                }),
            },
            unsupported_settings: self
                .unsupported_settings
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            warnings: self.warnings.iter().map(|value| bounded(value)).collect(),
        }
    }

    fn apply_tapping(&mut self, settings: sweets_config::InputSettings) {
        if self.touchpad {
            self.supported_settings
                .extend(["tap", "tap_drag", "tap_drag_lock"]);
            self.apply_bool(
                "tap",
                self.device.config_tap_enabled(),
                settings
                    .tap()
                    .unwrap_or_else(|| self.device.config_tap_default_enabled()),
                |device, value| device.config_tap_set_enabled(value),
            );
            self.apply_bool(
                "tap_drag",
                self.device.config_tap_drag_enabled(),
                settings
                    .tap_drag()
                    .unwrap_or_else(|| self.device.config_tap_default_drag_enabled()),
                |device, value| device.config_tap_set_drag_enabled(value),
            );
            let default_lock =
                self.device.config_tap_default_drag_lock_enabled() != DragLockState::Disabled;
            self.apply_bool(
                "tap_drag_lock",
                self.device.config_tap_drag_lock_enabled(),
                settings.tap_drag_lock().unwrap_or(default_lock),
                |device, value| {
                    device.config_tap_set_drag_lock_enabled(if value {
                        DragLockState::EnabledTimeout
                    } else {
                        DragLockState::Disabled
                    })
                },
            );
        } else {
            self.unsupported_if_configured("tap", settings.tap());
            self.unsupported_if_configured("tap_drag", settings.tap_drag());
            self.unsupported_if_configured("tap_drag_lock", settings.tap_drag_lock());
        }
    }

    fn apply_boolean_settings(&mut self, settings: sweets_config::InputSettings) {
        self.apply_optional_bool(
            "natural_scroll",
            settings.natural_scroll(),
            self.device.config_scroll_has_natural_scroll(),
            self.device.config_scroll_natural_scroll_enabled(),
            self.device.config_scroll_default_natural_scroll_enabled(),
            |device, value| device.config_scroll_set_natural_scroll_enabled(value),
        );
        self.apply_optional_bool(
            "left_handed",
            settings.left_handed(),
            self.device.config_left_handed_is_available(),
            self.device.config_left_handed(),
            self.device.config_left_handed_default(),
            |device, value| device.config_left_handed_set(value),
        );
        self.apply_optional_bool(
            "middle_emulation",
            settings.middle_emulation(),
            self.device.config_middle_emulation_is_available(),
            self.device.config_middle_emulation_enabled(),
            self.device.config_middle_emulation_default_enabled(),
            |device, value| device.config_middle_emulation_set_enabled(value),
        );
        self.apply_optional_bool(
            "disable_while_typing",
            settings.disable_while_typing(),
            self.device.config_dwt_is_available(),
            self.device.config_dwt_enabled(),
            self.device.config_dwt_default_enabled(),
            |device, value| device.config_dwt_set_enabled(value),
        );
    }

    fn apply_acceleration(&mut self, settings: sweets_config::InputSettings) {
        if self.device.config_accel_is_available() {
            self.supported_settings.push("accel_speed");
            self.apply_value(
                "accel_speed",
                self.device.config_accel_speed(),
                settings
                    .accel_speed()
                    .map(sweets_config::AccelSpeed::as_f64)
                    .unwrap_or_else(|| self.device.config_accel_default_speed()),
                |device, value| device.config_accel_set_speed(value),
            );
        } else {
            self.unsupported_if_configured("accel_speed", settings.accel_speed());
        }

        let profiles = self.device.config_accel_profiles();
        let configured = settings.accel_profile().map(libinput_profile);
        let target = configured.or_else(|| self.device.config_accel_default_profile());
        if let Some(target) = target.filter(|target| profiles.contains(target)) {
            self.supported_settings.push("accel_profile");
            self.apply_value(
                "accel_profile",
                self.device.config_accel_profile(),
                Some(target),
                |device, value| match value {
                    Some(value) => device.config_accel_set_profile(value),
                    None => Ok(()),
                },
            );
        } else if settings.accel_profile().is_some() {
            self.unsupported_settings.push("accel_profile");
        }
    }

    fn apply_optional_bool(
        &mut self,
        property: &'static str,
        configured: Option<bool>,
        supported: bool,
        current: bool,
        default: bool,
        set: impl FnOnce(&mut Device, bool) -> DeviceConfigResult,
    ) {
        if supported {
            self.supported_settings.push(property);
            self.apply_bool(property, current, configured.unwrap_or(default), set);
        } else {
            self.unsupported_if_configured(property, configured);
        }
    }

    fn apply_bool(
        &mut self,
        property: &'static str,
        current: bool,
        target: bool,
        set: impl FnOnce(&mut Device, bool) -> DeviceConfigResult,
    ) {
        self.apply_value(property, current, target, set);
    }

    fn apply_value<T: PartialEq>(
        &mut self,
        property: &'static str,
        current: T,
        target: T,
        set: impl FnOnce(&mut Device, T) -> DeviceConfigResult,
    ) {
        if current == target {
            return;
        }
        match set(&mut self.device, target) {
            Ok(()) => {}
            Err(DeviceConfigError::Unsupported) => {
                self.unsupported_settings.push(property);
                debug!(
                    id = self.id,
                    name = self.name,
                    property,
                    "native input setting is unsupported by this device"
                );
            }
            Err(DeviceConfigError::Invalid) => {
                let warning = format!("{property}: libinput rejected the validated value");
                self.warnings.push(warning);
                warn!(
                    id = self.id,
                    name = self.name,
                    property,
                    "failed to apply native input setting; preserving the previous value"
                );
            }
        }
    }

    fn unsupported_if_configured<T>(&mut self, property: &'static str, value: Option<T>) {
        if value.is_some() {
            self.unsupported_settings.push(property);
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
