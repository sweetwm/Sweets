use smithay::backend::{
    input::{Device, Event, InputEvent, Switch, SwitchState, SwitchToggleEvent},
    libinput::LibinputInputBackend,
};
use smithay::input::keyboard::LedState;
use tracing::{debug, info, trace, warn};

use super::{NativeBackend, input_device::NativeInputDevice, switch::SwitchUpdate};

impl NativeBackend {
    pub(crate) fn input_snapshot(&self, id: &str) -> Option<sweets_ipc::InputSnapshot> {
        self.input_devices
            .get(id)
            .map(NativeInputDevice::ipc_snapshot)
    }

    pub(crate) fn input_snapshots(&self) -> Vec<sweets_ipc::InputSnapshot> {
        let mut snapshots = self
            .input_devices
            .values()
            .map(NativeInputDevice::ipc_snapshot)
            .collect::<Vec<_>>();
        snapshots.sort_by(|first, second| first.id.0.cmp(&second.id.0));
        snapshots
    }

    /// scroll multiplier for the device that produced an axis event
    pub(crate) fn scroll_factor(
        &self,
        event: &impl Event<LibinputInputBackend>,
    ) -> sweets_config::ScrollFactor {
        if self.scaled_devices.is_empty() {
            return sweets_config::ScrollFactor::DEFAULT;
        }
        let device = event.device();
        self.scaled_devices
            .iter()
            .find(|(scaled, _)| *scaled == device)
            .map_or(sweets_config::ScrollFactor::DEFAULT, |(_, factor)| *factor)
    }

    fn refresh_scaled_devices(&mut self) {
        self.scaled_devices.clear();
        self.scaled_devices.extend(
            self.input_devices
                .values()
                .filter(|record| !record.scroll_factor().is_default())
                .map(|record| (record.device().clone(), record.scroll_factor())),
        );
    }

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
            _ => return,
        }
        self.refresh_scaled_devices();
    }

    pub(crate) fn handle_switch_toggle<E>(
        &mut self,
        event: &E,
    ) -> Option<sweets_config::SwitchTrigger>
    where
        E: Event<LibinputInputBackend> + SwitchToggleEvent<LibinputInputBackend>,
    {
        let kind = match event.switch()? {
            Switch::Lid => sweets_ipc::SwitchKind::Lid,
            Switch::TabletMode => sweets_ipc::SwitchKind::TabletMode,
            _ => return None,
        };
        let state = match event.state() {
            SwitchState::Off => sweets_ipc::SwitchState::Off,
            SwitchState::On => sweets_ipc::SwitchState::On,
        };
        let id = event.device().id();
        let Some(device) = self.input_devices.get_mut(&id) else {
            warn!(
                id,
                ?kind,
                ?state,
                "ignored switch event from an unknown input device"
            );
            return None;
        };
        let Some(update) = device.record_switch_state(kind, state) else {
            warn!(
                id,
                ?kind,
                ?state,
                "ignored switch event from a device without switch capability"
            );
            return None;
        };
        match update {
            SwitchUpdate::Initial => {
                debug!(id, ?kind, ?state, "recorded initial hardware switch state");
                return None;
            }
            SwitchUpdate::Duplicate => {
                trace!(
                    id,
                    ?kind,
                    ?state,
                    "coalesced duplicate hardware switch state"
                );
                return None;
            }
            SwitchUpdate::Transition => {
                info!(id, ?kind, ?state, "hardware switch changed state");
            }
        }
        Some(match (kind, state) {
            (sweets_ipc::SwitchKind::Lid, sweets_ipc::SwitchState::On) => {
                sweets_config::SwitchTrigger::LidClosed
            }
            (sweets_ipc::SwitchKind::Lid, sweets_ipc::SwitchState::Off) => {
                sweets_config::SwitchTrigger::LidOpen
            }
            (sweets_ipc::SwitchKind::TabletMode, sweets_ipc::SwitchState::On) => {
                sweets_config::SwitchTrigger::TabletModeOn
            }
            (sweets_ipc::SwitchKind::TabletMode, sweets_ipc::SwitchState::Off) => {
                sweets_config::SwitchTrigger::TabletModeOff
            }
        })
    }

    pub(crate) fn finish_switch_initialization(&mut self) {
        for device in self.input_devices.values_mut() {
            device.finish_switch_initialization();
        }
    }

    pub(crate) fn replace_input_config(&mut self, config: &sweets_config::InputConfig) {
        for device in self.input_devices.values_mut() {
            device.apply_config(config);
        }
        self.input_config = config.clone();
        self.refresh_scaled_devices();
    }

    pub(crate) fn update_keyboard_leds(&mut self, leds: LedState) {
        for device in self.input_devices.values_mut() {
            device.update_leds(leds);
        }
    }
}
