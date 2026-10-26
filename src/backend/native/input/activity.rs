use smithay::backend::{
    input::{Event, InputEvent},
    libinput::LibinputInputBackend,
};

use super::NativeBackend;

impl NativeBackend {
    pub(crate) fn has_input(&self, id: &str) -> bool {
        self.input_devices.contains_key(id)
    }

    pub(crate) fn input_activity_id(
        &self,
        event: &InputEvent<LibinputInputBackend>,
    ) -> Option<&str> {
        let device = match event {
            InputEvent::DeviceRemoved { device } => device.clone(),
            InputEvent::Keyboard { event } => event.device(),
            InputEvent::PointerMotion { event } => event.device(),
            InputEvent::PointerMotionAbsolute { event } => event.device(),
            InputEvent::PointerButton { event } => event.device(),
            InputEvent::PointerAxis { event } => event.device(),
            InputEvent::GestureSwipeBegin { event } => event.device(),
            InputEvent::GestureSwipeUpdate { event } => event.device(),
            InputEvent::GestureSwipeEnd { event } => event.device(),
            InputEvent::GesturePinchBegin { event } => event.device(),
            InputEvent::GesturePinchUpdate { event } => event.device(),
            InputEvent::GesturePinchEnd { event } => event.device(),
            InputEvent::GestureHoldBegin { event } => event.device(),
            InputEvent::GestureHoldEnd { event } => event.device(),
            InputEvent::TouchDown { event } => event.device(),
            InputEvent::TouchMotion { event } => event.device(),
            InputEvent::TouchUp { event } => event.device(),
            InputEvent::TabletToolAxis { event } => event.device(),
            InputEvent::TabletToolProximity { event } => event.device(),
            InputEvent::TabletToolTip { event } => event.device(),
            InputEvent::TabletToolButton { event } => event.device(),
            InputEvent::SwitchToggle { event } => event.device(),
            _ => return None,
        };
        self.input_devices
            .values()
            .find(|record| *record.device() == device)
            .map(|record| record.id.as_str())
    }
}
