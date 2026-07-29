use smithay::backend::{
    input::{Device, InputEvent},
    libinput::LibinputInputBackend,
};
use smithay::input::keyboard::LedState;

use super::{NativeBackend, input_device::NativeInputDevice};

impl NativeBackend {
    pub(crate) fn handle_input_event(
        &mut self,
        event: InputEvent<LibinputInputBackend>,
        leds: LedState,
    ) {
        match event {
            InputEvent::DeviceAdded { device } => {
                let record = NativeInputDevice::new(device, &self.input_config, leds);
                self.input_devices.insert(record.id.clone(), record);
            }
            InputEvent::DeviceRemoved { device } => {
                let id = device.id();
                if let Some(record) = self.input_devices.remove(&id) {
                    record.log("removed");
                }
            }
            _ => {}
        }
    }

    pub(crate) fn replace_input_config(&mut self, config: &sweets_config::InputConfig) {
        for device in self.input_devices.values_mut() {
            device.apply_config(config);
        }
        self.input_config = config.clone();
    }

    pub(crate) fn update_keyboard_leds(&mut self, leds: LedState) {
        for device in self.input_devices.values_mut() {
            device.update_leds(leds);
        }
    }
}
