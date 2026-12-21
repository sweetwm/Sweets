use smithay::{
    backend::input::{Device as SmithayDevice, DeviceCapability},
    reexports::input::{
        AccelProfile as LibinputAccelProfile, ClickMethod as LibinputClickMethod, Device,
        ScrollButtonLockState, ScrollMethod as LibinputScrollMethod, SendEventsMode, TapButtonMap,
    },
};
use sweets_config::ScrollFactor;

#[derive(Debug)]
pub(super) struct DeviceCapabilities {
    pub(super) keyboard: bool,
    pub(super) pointer: bool,
    pub(super) touch: bool,
    pub(super) tablet_tool: bool,
    pub(super) tablet_pad: bool,
    pub(super) gesture: bool,
    pub(super) switch: bool,
}

impl DeviceCapabilities {
    pub(super) fn from_device(device: &Device) -> Self {
        Self {
            keyboard: SmithayDevice::has_capability(device, DeviceCapability::Keyboard),
            pointer: SmithayDevice::has_capability(device, DeviceCapability::Pointer),
            touch: SmithayDevice::has_capability(device, DeviceCapability::Touch),
            tablet_tool: SmithayDevice::has_capability(device, DeviceCapability::TabletTool),
            tablet_pad: SmithayDevice::has_capability(device, DeviceCapability::TabletPad),
            gesture: SmithayDevice::has_capability(device, DeviceCapability::Gesture),
            switch: SmithayDevice::has_capability(device, DeviceCapability::Switch),
        }
    }

    pub(super) fn names(&self) -> Vec<&'static str> {
        [
            (self.keyboard, "keyboard"),
            (self.pointer, "pointer"),
            (self.touch, "touch"),
            (self.tablet_tool, "tablet-tool"),
            (self.tablet_pad, "tablet-pad"),
            (self.gesture, "gesture"),
            (self.switch, "switch"),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
    }
}

/// settings read back from libinput after applying a configuration
#[derive(Debug, Default)]
pub(super) struct EffectiveSettings(sweets_ipc::InputSettings);

impl EffectiveSettings {
    pub(super) fn read(
        device: &Device,
        touchpad: bool,
        scroll_factor: ScrollFactor,
        curves: &[Option<sweets_config::AccelCurve>; 2],
    ) -> Self {
        let scroll_methods = device.config_scroll_methods();
        let button_down = scroll_methods.contains(&LibinputScrollMethod::OnButtonDown);
        Self(sweets_ipc::InputSettings {
            enabled: send_events_mode(device),
            tap: touchpad.then(|| device.config_tap_enabled()),
            tap_drag: touchpad.then(|| device.config_tap_drag_enabled()),
            tap_drag_lock: touchpad.then(|| device.config_tap_drag_lock_enabled()),
            tap_button_map: touchpad
                .then(|| device.config_tap_button_map())
                .flatten()
                .and_then(|map| match map {
                    TapButtonMap::LeftRightMiddle => Some(sweets_ipc::TapButtonMap::Lrm),
                    TapButtonMap::LeftMiddleRight => Some(sweets_ipc::TapButtonMap::Lmr),
                    _ => None,
                }),
            natural_scroll: device
                .config_scroll_has_natural_scroll()
                .then(|| device.config_scroll_natural_scroll_enabled()),
            left_handed: device
                .config_left_handed_is_available()
                .then(|| device.config_left_handed()),
            middle_emulation: device
                .config_middle_emulation_is_available()
                .then(|| device.config_middle_emulation_enabled()),
            disable_while_typing: device
                .config_dwt_is_available()
                .then(|| device.config_dwt_enabled()),
            disable_while_trackpointing: device
                .config_dwtp_is_available()
                .then(|| device.config_dwtp_enabled()),
            accel_speed: device
                .config_accel_is_available()
                .then(|| device.config_accel_speed()),
            accel_profile: device
                .config_accel_profile()
                .and_then(|profile| match profile {
                    LibinputAccelProfile::Adaptive => Some(sweets_ipc::AccelProfile::Adaptive),
                    LibinputAccelProfile::Flat => Some(sweets_ipc::AccelProfile::Flat),
                    LibinputAccelProfile::Custom => Some(sweets_ipc::AccelProfile::Custom),
                    _ => None,
                }),
            accel_curve: curves[0].as_ref().map(ipc_curve),
            scroll_curve: curves[1].as_ref().map(ipc_curve),
            click_method: device
                .config_click_method()
                .and_then(|method| match method {
                    LibinputClickMethod::ButtonAreas => Some(sweets_ipc::ClickMethod::ButtonAreas),
                    LibinputClickMethod::Clickfinger => Some(sweets_ipc::ClickMethod::Clickfinger),
                    _ => None,
                }),
            scroll_method: (!scroll_methods.is_empty())
                .then(|| device.config_scroll_method())
                .flatten()
                .and_then(|method| match method {
                    LibinputScrollMethod::NoScroll => Some(sweets_ipc::ScrollMethod::None),
                    LibinputScrollMethod::TwoFinger => Some(sweets_ipc::ScrollMethod::TwoFinger),
                    LibinputScrollMethod::Edge => Some(sweets_ipc::ScrollMethod::Edge),
                    LibinputScrollMethod::OnButtonDown => {
                        Some(sweets_ipc::ScrollMethod::OnButtonDown)
                    }
                    _ => None,
                }),
            scroll_button: button_down.then(|| device.config_scroll_button()),
            scroll_button_lock: button_down
                .then(|| device.config_scroll_button_lock() == ScrollButtonLockState::Enabled),
            scroll_factor: Some(sweets_ipc::ScrollFactor {
                horizontal: scroll_factor.horizontal().as_f64(),
                vertical: scroll_factor.vertical().as_f64(),
            }),
        })
    }

    pub(super) fn ipc(&self) -> sweets_ipc::InputSettings {
        self.0.clone()
    }

    pub(super) fn enabled(&self) -> Option<sweets_ipc::InputEnabled> {
        self.0.enabled
    }
}

/// the mode a switchable device is in, None when it cannot be disabled
fn send_events_mode(device: &Device) -> Option<sweets_ipc::InputEnabled> {
    // ENABLED is zero bits, so only a disabling mode proves the device is
    // switchable at all
    let disabling = SendEventsMode::DISABLED | SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE;
    if !device.config_send_events_modes().intersects(disabling) {
        return None;
    }
    let mode = device.config_send_events_mode();
    // libinput keeps a device disabled when both disabling bits are set
    Some(if mode.contains(SendEventsMode::DISABLED) {
        sweets_ipc::InputEnabled::Disabled
    } else if mode.contains(SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE) {
        sweets_ipc::InputEnabled::DisabledOnExternalMouse
    } else {
        sweets_ipc::InputEnabled::Enabled
    })
}

pub(super) fn libinput_profile(profile: sweets_config::AccelProfile) -> LibinputAccelProfile {
    match profile {
        sweets_config::AccelProfile::Adaptive => LibinputAccelProfile::Adaptive,
        sweets_config::AccelProfile::Flat => LibinputAccelProfile::Flat,
        sweets_config::AccelProfile::Custom => LibinputAccelProfile::Custom,
    }
}

pub(super) fn libinput_click_method(method: sweets_config::ClickMethod) -> LibinputClickMethod {
    match method {
        sweets_config::ClickMethod::ButtonAreas => LibinputClickMethod::ButtonAreas,
        sweets_config::ClickMethod::Clickfinger => LibinputClickMethod::Clickfinger,
    }
}

pub(super) fn libinput_scroll_method(method: sweets_config::ScrollMethod) -> LibinputScrollMethod {
    match method {
        sweets_config::ScrollMethod::None => LibinputScrollMethod::NoScroll,
        sweets_config::ScrollMethod::TwoFinger => LibinputScrollMethod::TwoFinger,
        sweets_config::ScrollMethod::Edge => LibinputScrollMethod::Edge,
        sweets_config::ScrollMethod::OnButtonDown => LibinputScrollMethod::OnButtonDown,
    }
}

pub(super) fn libinput_tap_map(map: sweets_config::TapButtonMap) -> TapButtonMap {
    match map {
        sweets_config::TapButtonMap::LeftRightMiddle => TapButtonMap::LeftRightMiddle,
        sweets_config::TapButtonMap::LeftMiddleRight => TapButtonMap::LeftMiddleRight,
    }
}

fn ipc_curve(curve: &sweets_config::AccelCurve) -> sweets_ipc::AccelCurve {
    sweets_ipc::AccelCurve {
        step: curve.step(),
        points: curve.points().collect(),
    }
}
