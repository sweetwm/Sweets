use smithay::{
    backend::input::{Device as SmithayDevice, DeviceCapability},
    reexports::input::{AccelProfile as LibinputAccelProfile, Device},
};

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

#[derive(Debug, Default)]
pub(super) struct EffectiveSettings {
    pub(super) tap: Option<bool>,
    pub(super) tap_drag: Option<bool>,
    pub(super) tap_drag_lock: Option<bool>,
    pub(super) natural_scroll: Option<bool>,
    pub(super) left_handed: Option<bool>,
    pub(super) middle_emulation: Option<bool>,
    pub(super) disable_while_typing: Option<bool>,
    pub(super) accel_speed: Option<f64>,
    pub(super) accel_profile: Option<sweets_config::AccelProfile>,
}

impl EffectiveSettings {
    pub(super) fn read(device: &Device, touchpad: bool) -> Self {
        Self {
            tap: touchpad.then(|| device.config_tap_enabled()),
            tap_drag: touchpad.then(|| device.config_tap_drag_enabled()),
            tap_drag_lock: touchpad.then(|| device.config_tap_drag_lock_enabled()),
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
            accel_speed: device
                .config_accel_is_available()
                .then(|| device.config_accel_speed()),
            accel_profile: device.config_accel_profile().and_then(config_profile),
        }
    }
}

pub(super) fn libinput_profile(profile: sweets_config::AccelProfile) -> LibinputAccelProfile {
    match profile {
        sweets_config::AccelProfile::Adaptive => LibinputAccelProfile::Adaptive,
        sweets_config::AccelProfile::Flat => LibinputAccelProfile::Flat,
    }
}

fn config_profile(profile: LibinputAccelProfile) -> Option<sweets_config::AccelProfile> {
    match profile {
        LibinputAccelProfile::Adaptive => Some(sweets_config::AccelProfile::Adaptive),
        LibinputAccelProfile::Flat => Some(sweets_config::AccelProfile::Flat),
        _ => None,
    }
}
