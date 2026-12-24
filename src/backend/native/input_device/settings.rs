use smithay::reexports::input::{
    Device, DeviceConfigError, DeviceConfigResult, DragLockState, ScrollButtonLockState,
    ScrollMethod as LibinputScrollMethod, SendEventsMode, TapButtonMap,
};
use sweets_config::{InputEnabled, InputSettings, ScrollFactor};
use tracing::{debug, info, warn};

use super::{
    NativeInputDevice,
    snapshot::{libinput_click_method, libinput_scroll_method, libinput_tap_map},
};

impl NativeInputDevice {
    /// applies every libinput setting, restoring the device default for each
    /// one the configuration leaves out
    pub(super) fn apply_settings(&mut self, settings: &InputSettings, forced: Option<bool>) {
        self.apply_send_events(settings, forced);
        self.apply_tapping(settings);
        self.apply_boolean_settings(settings);
        self.apply_acceleration(settings);
        self.apply_scrolling(settings);
        self.supported_settings.push("scroll_factor");
        self.scroll_factor = settings.scroll_factor().unwrap_or(ScrollFactor::DEFAULT);
    }

    /// forced is a runtime toggle_input, which overrides the configuration
    /// for as long as it lives
    fn apply_send_events(&mut self, settings: &InputSettings, forced: Option<bool>) {
        let available = self.device.config_send_events_modes();
        // ENABLED is zero bits, so a device is switchable only when it offers
        // a disabling mode; libinput warns against testing ENABLED as a mask
        let disabling = SendEventsMode::DISABLED | SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE;
        let requested = forced.map(InputEnabled::from).or(settings.enabled());
        if !available.intersects(disabling) {
            self.unsupported_if_configured("enabled", requested);
            return;
        }
        let wanted = send_events_mode(requested.unwrap_or(InputEnabled::Enabled));
        // a mode this device does not offer falls back to libinput's default
        let target = if available.contains(wanted) {
            self.supported_settings.push("enabled");
            wanted
        } else {
            self.unsupported_if_configured("enabled", requested);
            SendEventsMode::ENABLED
        };
        let current = self.device.config_send_events_mode();
        if current != target {
            // a device that stops responding must be explainable from the log
            info!(
                id = self.id,
                name = self.name,
                mode = mode_name(target),
                forced = forced.is_some(),
                "changing native input device event delivery"
            );
        }
        self.apply_value("enabled", current, target, |device, mode| {
            device.config_send_events_set_mode(mode)
        });
    }

    fn apply_tapping(&mut self, settings: &InputSettings) {
        if !self.touchpad {
            self.unsupported_if_configured("tap", settings.tap());
            self.unsupported_if_configured("tap_drag", settings.tap_drag());
            self.unsupported_if_configured("tap_drag_lock", settings.tap_drag_lock());
            self.unsupported_if_configured("tap_button_map", settings.tap_button_map());
            return;
        }
        self.supported_settings
            .extend(["tap", "tap_drag", "tap_drag_lock"]);
        self.apply_value(
            "tap",
            self.device.config_tap_enabled(),
            settings
                .tap()
                .unwrap_or_else(|| self.device.config_tap_default_enabled()),
            |device, value| device.config_tap_set_enabled(value),
        );
        self.apply_value(
            "tap_drag",
            self.device.config_tap_drag_enabled(),
            settings
                .tap_drag()
                .unwrap_or_else(|| self.device.config_tap_default_drag_enabled()),
            |device, value| device.config_tap_set_drag_enabled(value),
        );
        let default_lock =
            self.device.config_tap_default_drag_lock_enabled() != DragLockState::Disabled;
        self.apply_value(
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
        let default_map = self.device.config_tap_default_button_map();
        // libinput offers both maps on every device that has a tap map at all
        let maps = if default_map.is_some() {
            vec![TapButtonMap::LeftRightMiddle, TapButtonMap::LeftMiddleRight]
        } else {
            Vec::new()
        };
        self.apply_choice(
            "tap_button_map",
            settings.tap_button_map().map(libinput_tap_map),
            Choice {
                default: default_map,
                available: maps,
                current: self.device.config_tap_button_map(),
            },
            Device::config_tap_set_button_map,
        );
    }

    fn apply_boolean_settings(&mut self, settings: &InputSettings) {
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
        self.apply_optional_bool(
            "disable_while_trackpointing",
            settings.disable_while_trackpointing(),
            self.device.config_dwtp_is_available(),
            self.device.config_dwtp_enabled(),
            self.device.config_dwtp_default_enabled(),
            |device, value| device.config_dwtp_set_enabled(value),
        );
    }

    fn apply_acceleration(&mut self, settings: &InputSettings) {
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
        self.apply_profile(settings);
        self.apply_choice(
            "click_method",
            settings.click_method().map(libinput_click_method),
            Choice {
                default: self.device.config_click_default_method(),
                available: self.device.config_click_methods(),
                current: self.device.config_click_method(),
            },
            Device::config_click_set_method,
        );
    }

    fn apply_scrolling(&mut self, settings: &InputSettings) {
        let mut methods = self.device.config_scroll_methods();
        // libinput encodes "no scroll" as zero, so the bitmask never lists it
        if !methods.is_empty() {
            methods.push(LibinputScrollMethod::NoScroll);
        }
        let button_down = methods.contains(&LibinputScrollMethod::OnButtonDown);
        self.apply_choice(
            "scroll_method",
            settings.scroll_method().map(libinput_scroll_method),
            Choice {
                default: self.device.config_scroll_default_method(),
                available: methods,
                current: self.device.config_scroll_method(),
            },
            Device::config_scroll_set_method,
        );
        if !button_down {
            self.unsupported_if_configured("scroll_button", settings.scroll_button());
            self.unsupported_if_configured("scroll_button_lock", settings.scroll_button_lock());
            return;
        }
        self.supported_settings
            .extend(["scroll_button", "scroll_button_lock"]);
        self.apply_value(
            "scroll_button",
            self.device.config_scroll_button(),
            settings
                .scroll_button()
                .map(sweets_config::ScrollButton::code)
                .unwrap_or_else(|| self.device.config_scroll_default_button()),
            Device::config_scroll_set_button,
        );
        let default_lock =
            self.device.config_scroll_default_button_lock() == ScrollButtonLockState::Enabled;
        self.apply_value(
            "scroll_button_lock",
            self.device.config_scroll_button_lock() == ScrollButtonLockState::Enabled,
            settings.scroll_button_lock().unwrap_or(default_lock),
            |device, value| {
                device.config_scroll_set_button_lock(if value {
                    ScrollButtonLockState::Enabled
                } else {
                    ScrollButtonLockState::Disabled
                })
            },
        );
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
            self.apply_value(property, current, configured.unwrap_or(default), set);
        } else {
            self.unsupported_if_configured(property, configured);
        }
    }

    /// picks one of the values a device offers, falling back to its default
    fn apply_choice<T: Copy + PartialEq>(
        &mut self,
        property: &'static str,
        configured: Option<T>,
        choice: Choice<T>,
        set: impl FnOnce(&mut Device, T) -> DeviceConfigResult,
    ) {
        let target = choice.target(configured);
        if configured.is_some() && target != configured {
            self.unsupported_if_configured(property, configured);
        } else if target.is_some() {
            self.supported_settings.push(property);
        }
        if let Some(target) = target {
            self.apply_value(property, choice.current, Some(target), |device, value| {
                value.map_or(Ok(()), |value| set(device, value))
            });
        }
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

    pub(super) fn unsupported_if_configured<T>(
        &mut self,
        property: &'static str,
        value: Option<T>,
    ) {
        if value.is_some() {
            self.unsupported_settings.push(property);
            debug!(
                id = self.id,
                name = self.name,
                property,
                "native input device does not offer a configured setting"
            );
        }
    }
}

fn send_events_mode(enabled: InputEnabled) -> SendEventsMode {
    match enabled {
        InputEnabled::Enabled => SendEventsMode::ENABLED,
        InputEnabled::Disabled => SendEventsMode::DISABLED,
        InputEnabled::DisabledOnExternalMouse => SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE,
    }
}

/// names the mode actually written, which a fallback may have changed
fn mode_name(mode: SendEventsMode) -> &'static str {
    if mode.contains(SendEventsMode::DISABLED) {
        InputEnabled::Disabled.name()
    } else if mode.contains(SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE) {
        InputEnabled::DisabledOnExternalMouse.name()
    } else {
        InputEnabled::Enabled.name()
    }
}

/// what a device reports about one multiple-choice setting
struct Choice<T> {
    default: Option<T>,
    available: Vec<T>,
    current: Option<T>,
}

impl<T: Copy + PartialEq> Choice<T> {
    /// the configured value if the device offers it, otherwise the device default
    fn target(&self, configured: Option<T>) -> Option<T> {
        [configured, self.default]
            .into_iter()
            .flatten()
            .find(|value| self.available.contains(value))
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, LibinputScrollMethod as Method};

    #[test]
    fn an_unsupported_choice_falls_back_to_the_device_default() {
        let touchpad = Choice {
            default: Some(Method::TwoFinger),
            available: vec![Method::TwoFinger, Method::Edge, Method::NoScroll],
            // an earlier configuration's override, which must not decide anything
            current: Some(Method::NoScroll),
        };
        assert_eq!(touchpad.target(Some(Method::Edge)), Some(Method::Edge));
        assert_eq!(touchpad.target(None), Some(Method::TwoFinger));
        assert_eq!(
            touchpad.target(Some(Method::OnButtonDown)),
            Some(Method::TwoFinger)
        );

        let without_choice = Choice {
            default: None,
            available: Vec::new(),
            current: None,
        };
        assert_eq!(without_choice.target(Some(Method::Edge)), None);
        assert_eq!(without_choice.target(None), None);
    }
}
