use smithay::backend::{
    input::{Device, DeviceCapability, InputEvent},
    libinput::LibinputInputBackend,
};
use tracing::info;

use super::NativeBackend;

impl NativeBackend {
    pub(crate) fn handle_input_event(&mut self, event: InputEvent<LibinputInputBackend>) {
        match event {
            InputEvent::DeviceAdded { device } => {
                let id = device.id();
                self.input_devices.insert(id.clone());
                log_input_device("discovered", &id, &device);
            }
            InputEvent::DeviceRemoved { device } => {
                let id = device.id();
                self.input_devices.remove(&id);
                log_input_device("removed", &id, &device);
            }
            _ => {}
        }
    }
}

fn log_input_device(action: &'static str, id: &str, device: &impl Device) {
    let capabilities = [
        (DeviceCapability::Keyboard, "keyboard"),
        (DeviceCapability::Pointer, "pointer"),
        (DeviceCapability::Touch, "touch"),
        (DeviceCapability::TabletTool, "tablet-tool"),
        (DeviceCapability::TabletPad, "tablet-pad"),
        (DeviceCapability::Gesture, "gesture"),
        (DeviceCapability::Switch, "switch"),
    ]
    .into_iter()
    .filter_map(|(capability, name)| device.has_capability(capability).then_some(name))
    .collect::<Vec<_>>();

    info!(
        action,
        id,
        name = %device.name(),
        syspath = ?device.syspath(),
        ?capabilities,
        "native input device"
    );
}
