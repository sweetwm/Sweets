use smithay::backend::{
    input::{Device, Event, InputEvent, Switch, SwitchState, SwitchToggleEvent},
    libinput::LibinputInputBackend,
};
use smithay::input::keyboard::LedState;
use sweets_config::InputSelector;
use tracing::{debug, info, trace, warn};

use super::{NativeBackend, input_device::NativeInputDevice, switch::SwitchUpdate};

/// removed switch devices whose last state is kept, laptop has one or two
const RETAINED_SWITCH_LIMIT: usize = 8;

/// toggle_input selectors whose override is live, matching the rule limit
const OVERRIDE_LIMIT: usize = 64;

/// selectors a toggle_input binding has forced on or off, applied after the
/// configuration in declaration order the way input rules are
#[derive(Debug, Default)]
pub(super) struct InputOverrides(Vec<(InputSelector, bool)>);

impl InputOverrides {
    /// what the overrides force on one device, if any
    pub(super) fn resolve(&self, name: &str, touchpad: bool) -> Option<bool> {
        self.0
            .iter()
            .filter(|(selector, _)| selector.matches(name, true, touchpad))
            .map(|(_, enabled)| *enabled)
            .next_back()
    }

    fn take(&mut self, selector: &InputSelector) -> Option<bool> {
        let position = self.0.iter().position(|(held, _)| held == selector)?;
        Some(self.0.remove(position).1)
    }

    fn push(&mut self, selector: &InputSelector, enabled: bool) -> bool {
        if self.0.len() == OVERRIDE_LIMIT {
            return false;
        }
        self.0.push((selector.clone(), enabled));
        true
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

fn switch_trigger(
    kind: sweets_ipc::SwitchKind,
    state: sweets_ipc::SwitchState,
) -> sweets_config::SwitchTrigger {
    match (kind, state) {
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
    }
}

impl NativeBackend {
    /// whether any lid this seat has is shut, None when the seat has no lid
    pub(crate) fn lid_is_closed(&self) -> Option<bool> {
        let mut lid = None;
        for state in self
            .input_devices
            .values()
            .filter_map(NativeInputDevice::lid_state)
        {
            lid = Some(lid.unwrap_or(false) || state == sweets_ipc::SwitchState::On);
        }
        lid
    }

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
                let retained =
                    Device::syspath(&device).and_then(|path| self.retained_switches.remove(&path));
                let record = NativeInputDevice::new(
                    device,
                    &self.input_config,
                    &self.input_overrides,
                    leds,
                    retained,
                );
                self.input_devices.insert(record.id.clone(), record);
            }
            InputEvent::DeviceRemoved { device } => {
                let id = device.id();
                if let Some(record) = self.input_devices.remove(&id) {
                    record.log("removed");
                    self.retain_switch_states(&record);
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
        Some(switch_trigger(kind, state))
    }

    /// Ends switch admission for new devices and returns the transitions a
    /// re-added device reveals, such as a lid opened while suspended.
    pub(crate) fn finish_switch_initialization(&mut self) -> Vec<sweets_config::SwitchTrigger> {
        let mut triggers = Vec::new();
        for device in self.input_devices.values_mut() {
            for (kind, state) in device.finish_switch_initialization() {
                info!(
                    id = device.id,
                    ?kind,
                    ?state,
                    "hardware switch changed state while its device was away"
                );
                triggers.push(switch_trigger(kind, state));
            }
        }
        triggers
    }

    fn retain_switch_states(&mut self, record: &NativeInputDevice) {
        let Some((path, states)) = record.retained_switch_states() else {
            return;
        };
        if self.retained_switches.len() >= RETAINED_SWITCH_LIMIT
            && !self.retained_switches.contains_key(&path)
        {
            debug!(
                ?path,
                "not retaining switch state: too many removed switch devices"
            );
            return;
        }
        self.retained_switches.insert(path, states);
    }

    pub(crate) fn replace_input_config(&mut self, config: &sweets_config::InputConfig) {
        // a reload is what restores the configured value a toggle displaced
        self.input_overrides.clear();
        self.input_config = config.clone();
        self.reapply_input_config();
    }

    /// flips whether the devices a selector matches deliver input
    pub(crate) fn toggle_input(&mut self, selector: &InputSelector) {
        let matched = self.selected_devices(selector).count();
        if matched == 0 {
            debug!(
                selector = selector.as_str(),
                "toggle_input matched no input device"
            );
            return;
        }
        // a second press drops the override rather than forcing the opposite,
        // so the configured value always comes back
        if self.input_overrides.take(selector).is_none() {
            let target = !self.selector_delivers(selector);
            if !self.input_overrides.push(selector, target) {
                debug!(
                    selector = selector.as_str(),
                    "toggle_input refused: too many live overrides"
                );
                return;
            }
        }
        self.reapply_input_config();
        // read the outcome back, since a broader selector's override may still
        // apply to the same devices
        let enabled = self.selector_delivers(selector);
        info!(
            selector = selector.as_str(),
            enabled, matched, "toggled native input devices"
        );
    }

    fn selected_devices(
        &self,
        selector: &InputSelector,
    ) -> impl Iterator<Item = &NativeInputDevice> {
        self.input_devices
            .values()
            .filter(move |record| record.matches(selector))
    }

    /// whether any device a selector names can still deliver input
    fn selector_delivers(&self, selector: &InputSelector) -> bool {
        self.selected_devices(selector).any(|record| {
            record
                .resolved_enabled(&self.input_config, &self.input_overrides)
                .delivers()
        })
    }

    fn reapply_input_config(&mut self) {
        for device in self.input_devices.values_mut() {
            device.apply_config(&self.input_config, &self.input_overrides);
        }
        self.refresh_scaled_devices();
    }

    pub(crate) fn update_keyboard_leds(&mut self, leds: LedState) {
        for device in self.input_devices.values_mut() {
            device.update_leds(leds);
        }
    }
}
