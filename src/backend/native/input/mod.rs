mod activity;
mod overrides;

use std::io;

use smithay::backend::{
    input::{Device, Event, InputEvent, Switch, SwitchState, SwitchToggleEvent},
    libinput::LibinputInputBackend,
};
use smithay::input::keyboard::LedState;
use smithay::reexports::input::{self as libinput, event};
use sweets_config::InputSelector;
use tracing::{debug, info, trace, warn};

pub(super) use self::overrides::InputOverrides;
use super::{
    NativeBackend,
    input_device::NativeInputDevice,
    switch::{SwitchUpdate, shut_lid_away},
};

/// removed switch devices whose last state is kept, laptop has one or two
const RETAINED_SWITCH_LIMIT: usize = 8;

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
    /// Drains the device lifecycle batch libinput queues synchronously while
    /// assigning or resuming a seat, before its fd necessarily becomes ready.
    pub(super) fn drain_queued_input_devices(&mut self, leds: LedState) -> io::Result<()> {
        self.libinput.dispatch()?;
        let events = self.libinput.by_ref().collect::<Vec<_>>();

        for event in events {
            match event {
                libinput::Event::Device(event::DeviceEvent::Added(event)) => {
                    let device = event::EventTrait::device(&event);
                    self.handle_input_event(InputEvent::DeviceAdded { device }, leds);
                }
                libinput::Event::Device(event::DeviceEvent::Removed(event)) => {
                    let device = event::EventTrait::device(&event);
                    self.handle_input_event(InputEvent::DeviceRemoved { device }, leds);
                }
                libinput::Event::Switch(event::SwitchEvent::Toggle(event)) => {
                    let _ = self.handle_switch_toggle(&event);
                }
                _ => {
                    warn!("ignored a non-lifecycle event in libinput's synchronous device batch");
                }
            }
        }
        Ok(())
    }

    /// whether any lid this seat has is shut, None when the seat has no lid
    pub(crate) fn lid_is_closed(&self) -> Option<bool> {
        let mut lid = None;
        for state in self
            .input_devices
            .values()
            .filter_map(NativeInputDevice::lid_state)
            .chain(shut_lid_away(&self.retained_switches))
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

    /// moves whenever `input_snapshots` may have changed
    pub(crate) fn input_revision(&self) -> u64 {
        self.input_devices.revision()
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
    /// re-added device reveals, such as a lid opened while suspended
    pub(crate) fn finish_switch_initialization(&mut self) -> Vec<sweets_config::SwitchTrigger> {
        let mut triggers = Vec::new();
        // every turn asks, so an idle answer must not move the input revision
        if !self
            .input_devices
            .values()
            .any(NativeInputDevice::switches_are_initializing)
        {
            return triggers;
        }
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
        self.input_config = config.clone();
        self.reapply_input_config();
    }

    /// drops every toggle_input override, which is what an accepted reload
    /// restoring the configured value means
    pub(crate) fn clear_input_overrides(&mut self) {
        if self.input_overrides.is_empty() {
            return;
        }
        self.input_overrides.clear();
        debug!("an accepted reload dropped every toggle_input override");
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
        use sweets_ipc::InputEnabled;
        let (mut enabled, mut disabled, mut conditional, mut unsupported) = (0, 0, 0, 0);
        for device in self.selected_devices(selector) {
            match device.effective_enabled() {
                Some(InputEnabled::Enabled) => enabled += 1,
                Some(InputEnabled::Disabled) => disabled += 1,
                Some(InputEnabled::DisabledOnExternalMouse) => conditional += 1,
                None => unsupported += 1,
            }
        }
        info!(
            selector = selector.as_str(),
            enabled_devices = enabled,
            disabled_devices = disabled,
            disabled_on_external_mouse_devices = conditional,
            unsupported_devices = unsupported,
            matched,
            "read back native input modes after toggle"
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

    /// whether any device a selector names is configured to deliver input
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
