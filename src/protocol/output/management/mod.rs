use std::{collections::HashMap, mem};

use smithay::reexports::{
    wayland_protocols_wlr::output_management::v1::server::{
        zwlr_output_configuration_head_v1, zwlr_output_configuration_v1, zwlr_output_head_v1,
        zwlr_output_manager_v1, zwlr_output_mode_v1,
    },
    wayland_server::{
        Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
        backend::ClientId,
    },
};

use super::{State, security};
use crate::{
    backend::{AdvertisedMode, OutputHeadSnapshot, listed_modes},
    protocol::unhandled,
};
use tracing::info;

mod candidate;
mod publication;

pub(crate) use candidate::rules_from_heads;
use candidate::{protocol_scale, protocol_transform, rules_for_configuration};
use publication::{finish_heads, send_head};

const VERSION: u32 = 4;
const MAX_CONFIGURATIONS_PER_CLIENT: usize = 16;
const MAX_PENDING_REQUESTS: usize = 16;

type Manager = zwlr_output_manager_v1::ZwlrOutputManagerV1;
type Head = zwlr_output_head_v1::ZwlrOutputHeadV1;
type Mode = zwlr_output_mode_v1::ZwlrOutputModeV1;
type Configuration = zwlr_output_configuration_v1::ZwlrOutputConfigurationV1;
type ConfigurationHead = zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1;

#[derive(Debug)]
struct ClientState {
    manager: Manager,
    heads: HashMap<String, (Head, Vec<Mode>)>,
    configurations: HashMap<Configuration, ConfigurationState>,
}

#[derive(Debug)]
enum ConfigurationState {
    Ongoing(HashMap<String, PendingHead>),
    Finished,
}

#[derive(Clone, Debug)]
struct PendingHead {
    enabled: bool,
    mode: AdvertisedMode,
    position: (i32, i32),
    scale: sweets_config::MonitorScale,
    transform: sweets_config::MonitorTransform,
    adaptive_sync: sweets_config::AdaptiveSyncMode,
    invalid: bool,
}

#[derive(Clone, Debug)]
struct HeadData {
    name: String,
    serial: u32,
}

#[derive(Clone, Debug)]
struct ModeData {
    output: String,
    mode: AdvertisedMode,
}

pub(in crate::protocol) enum ConfigurationHeadState {
    Cancelled,
    Active {
        output: String,
        configuration: Configuration,
    },
}

pub(crate) struct OutputManagementRequest {
    pub(crate) apply: bool,
    pub(crate) rules: Vec<sweets_config::MonitorRule>,
    serial: u32,
    response: Configuration,
}

impl OutputManagementRequest {
    pub(crate) fn succeeded(self) {
        self.response.succeeded();
    }

    pub(crate) fn failed(self) {
        self.response.failed();
    }

    pub(crate) fn cancelled(self) {
        self.response.cancelled();
    }
}

pub(in crate::protocol) struct OutputManagementState {
    display: DisplayHandle,
    serial: u32,
    clients: HashMap<ClientId, ClientState>,
    snapshot: Vec<OutputHeadSnapshot>,
    pending: Vec<OutputManagementRequest>,
}

impl OutputManagementState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, Manager, _>(VERSION, ());
        Self {
            display: display.clone(),
            serial: 0,
            clients: HashMap::new(),
            snapshot: Vec::new(),
            pending: Vec::new(),
        }
    }

    fn replace_snapshot(&mut self, snapshot: Vec<OutputHeadSnapshot>) {
        if self.snapshot == snapshot {
            return;
        }
        for output in &snapshot {
            let known = self
                .snapshot
                .iter()
                .any(|old| old.name == output.name && old.modes == output.modes);
            let (listed, cut) = listed_modes(
                &output.modes,
                output.current_mode,
                sweets_ipc::MAX_MODES_PER_OUTPUT,
            );
            if cut > 0 && !known {
                info!(
                    output = output.name,
                    listed = listed.len(),
                    cut,
                    "IPC mode list cut to its limit"
                );
            }
        }
        self.serial = self.serial.wrapping_add(1);
        self.snapshot = snapshot.clone();
        for client in self.clients.values_mut() {
            finish_heads(client);
            let Some(connection) = client.manager.client() else {
                continue;
            };
            for output in &snapshot {
                send_head::<State>(&self.display, &connection, client, output, self.serial);
            }
            client.manager.done(self.serial);
        }
    }
}

impl State {
    pub(crate) fn sync_output_management(&mut self, snapshot: Vec<OutputHeadSnapshot>) {
        self.output_management.replace_snapshot(snapshot);
    }

    /// moves whenever `output_management_snapshot` changes
    pub(crate) fn output_management_serial(&self) -> u32 {
        self.output_management.serial
    }

    pub(crate) fn output_management_snapshot(&self) -> &[OutputHeadSnapshot] {
        &self.output_management.snapshot
    }

    pub(crate) fn take_output_management_requests(&mut self) -> Vec<OutputManagementRequest> {
        mem::take(&mut self.output_management.pending)
    }

    pub(crate) fn output_management_request_is_current(
        &self,
        request: &OutputManagementRequest,
    ) -> bool {
        self.output_management.serial == request.serial
    }
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        state: &mut Self,
        display: &DisplayHandle,
        client: &Client,
        manager: New<Manager>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(manager, ());
        if state.output_management.clients.contains_key(&client.id()) {
            manager.finished();
            return;
        }
        let mut client_state = ClientState {
            manager: manager.clone(),
            heads: HashMap::new(),
            configurations: HashMap::new(),
        };
        for output in &state.output_management.snapshot {
            send_head::<Self>(
                display,
                client,
                &mut client_state,
                output,
                state.output_management.serial,
            );
        }
        state
            .output_management
            .clients
            .insert(client.id(), client_state);
        manager.done(state.output_management.serial);
    }

    fn can_view(client: Client, _data: &()) -> bool {
        security::client_may_use(&client, sweets_config::PermissionProtocol::OutputManagement)
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        manager: &Manager,
        request: zwlr_output_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let Some(client_state) = state.output_management.clients.get(&client.id()) else {
            return;
        };
        if client_state.manager != *manager {
            return;
        }
        match request {
            zwlr_output_manager_v1::Request::CreateConfiguration { id, serial } => {
                let configuration = data_init.init(id, serial);
                if client_state.configurations.len() == MAX_CONFIGURATIONS_PER_CLIENT {
                    configuration.cancelled();
                    return;
                }
                if serial != state.output_management.serial {
                    configuration.cancelled();
                }
                if let Some(client) = state.output_management.clients.get_mut(&client.id()) {
                    client
                        .configurations
                        .insert(configuration, ConfigurationState::Ongoing(HashMap::new()));
                }
            }
            zwlr_output_manager_v1::Request::Stop => {
                if let Some(client) = state.output_management.clients.remove(&client.id()) {
                    client.manager.finished();
                }
            }
            _ => unhandled::request(manager),
        }
    }

    fn destroyed(state: &mut Self, client: ClientId, resource: &Manager, _data: &()) {
        if state
            .output_management
            .clients
            .get(&client)
            .is_some_and(|client| client.manager == *resource)
        {
            state.output_management.clients.remove(&client);
        }
    }
}

impl Dispatch<Configuration, u32> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        configuration: &Configuration,
        request: zwlr_output_configuration_v1::Request,
        serial: &u32,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_configuration_v1::Request::EnableHead { id, head } => {
                enable_head(state, client, configuration, *serial, id, head, data_init);
            }
            zwlr_output_configuration_v1::Request::DisableHead { head } => {
                configure_head(state, client, configuration, *serial, &head, false);
            }
            zwlr_output_configuration_v1::Request::Apply => {
                finish_configuration(state, client.id(), configuration, *serial, true);
            }
            zwlr_output_configuration_v1::Request::Test => {
                finish_configuration(state, client.id(), configuration, *serial, false);
            }
            zwlr_output_configuration_v1::Request::Destroy => {
                if let Some(client) = state.output_management.clients.get_mut(&client.id()) {
                    client.configurations.remove(configuration);
                }
            }
            _ => unhandled::request(configuration),
        }
    }
}

fn enable_head(
    state: &mut State,
    client: &Client,
    configuration: &Configuration,
    serial: u32,
    id: New<ConfigurationHead>,
    head: Head,
    data_init: &mut DataInit<'_, State>,
) {
    let Some(data) = head.data::<HeadData>() else {
        data_init.init(id, ConfigurationHeadState::Cancelled);
        return;
    };
    let name = data.name.clone();
    if data.serial != state.output_management.serial
        || serial != state.output_management.serial
        || !configure_head(state, client, configuration, serial, &head, true)
    {
        data_init.init(id, ConfigurationHeadState::Cancelled);
        return;
    }
    data_init.init(
        id,
        ConfigurationHeadState::Active {
            output: name,
            configuration: configuration.clone(),
        },
    );
}

fn configure_head(
    state: &mut State,
    client: &Client,
    configuration: &Configuration,
    serial: u32,
    head: &Head,
    enabled: bool,
) -> bool {
    if serial != state.output_management.serial {
        return false;
    }
    let Some(data) = head.data::<HeadData>() else {
        return false;
    };
    if data.serial != state.output_management.serial {
        return false;
    }
    let name = data.name.clone();
    let Some(snapshot) = state
        .output_management
        .snapshot
        .iter()
        .find(|output| output.name == name)
        .cloned()
    else {
        return false;
    };
    let Some(client) = state.output_management.clients.get_mut(&client.id()) else {
        return false;
    };
    let Some(ConfigurationState::Ongoing(pending)) = client.configurations.get_mut(configuration)
    else {
        configuration.post_error(
            zwlr_output_configuration_v1::Error::AlreadyUsed,
            "configuration has already been used",
        );
        return false;
    };
    if pending.contains_key(&name) {
        configuration.post_error(
            zwlr_output_configuration_v1::Error::AlreadyConfiguredHead,
            "head has already been configured",
        );
        return false;
    }
    pending.insert(
        name,
        PendingHead {
            enabled,
            mode: snapshot.current_mode,
            position: snapshot.position,
            scale: snapshot.scale,
            transform: snapshot.transform,
            adaptive_sync: snapshot.adaptive_sync_mode,
            invalid: false,
        },
    );
    true
}

impl Dispatch<ConfigurationHead, ConfigurationHeadState> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        head: &ConfigurationHead,
        request: zwlr_output_configuration_head_v1::Request,
        data: &ConfigurationHeadState,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let ConfigurationHeadState::Active {
            output,
            configuration,
        } = data
        else {
            return;
        };
        match request {
            zwlr_output_configuration_head_v1::Request::SetMode { mode } => {
                let selected = mode_for_resource(state, output, &mode);
                let Some(pending) = pending_head(state, configuration, output) else {
                    return;
                };
                match selected {
                    Some(mode) => pending.mode = mode,
                    None => {
                        pending.invalid = true;
                        head.post_error(
                            zwlr_output_configuration_head_v1::Error::InvalidMode,
                            "mode does not belong to this head",
                        );
                    }
                }
            }
            zwlr_output_configuration_head_v1::Request::SetCustomMode { .. } => {
                if let Some(pending) = pending_head(state, configuration, output) {
                    pending.invalid = true;
                }
                head.post_error(
                    zwlr_output_configuration_head_v1::Error::InvalidMode,
                    "custom modes are not supported",
                );
            }
            zwlr_output_configuration_head_v1::Request::SetPosition { x, y } => {
                if let Some(pending) = pending_head(state, configuration, output) {
                    pending.position = (x, y);
                }
            }
            zwlr_output_configuration_head_v1::Request::SetTransform { transform } => {
                let parsed = protocol_transform(transform);
                let Some(pending) = pending_head(state, configuration, output) else {
                    return;
                };
                match parsed {
                    Some(transform) => pending.transform = transform,
                    None => {
                        pending.invalid = true;
                        head.post_error(
                            zwlr_output_configuration_head_v1::Error::InvalidTransform,
                            "unknown output transform",
                        );
                    }
                }
            }
            zwlr_output_configuration_head_v1::Request::SetScale { scale } => {
                let parsed = protocol_scale(scale);
                let Some(pending) = pending_head(state, configuration, output) else {
                    return;
                };
                match parsed {
                    Some(scale) => pending.scale = scale,
                    None => {
                        pending.invalid = true;
                        head.post_error(
                            zwlr_output_configuration_head_v1::Error::InvalidScale,
                            "scale is outside Sweets' supported range",
                        );
                    }
                }
            }
            zwlr_output_configuration_head_v1::Request::SetAdaptiveSync { state: requested } => {
                let supported = state
                    .output_management
                    .snapshot
                    .iter()
                    .find(|snapshot| snapshot.name == *output)
                    .is_some_and(|snapshot| snapshot.adaptive_sync_supported);
                let parsed = match requested {
                    WEnum::Value(zwlr_output_head_v1::AdaptiveSyncState::Enabled) if supported => {
                        Some(true)
                    }
                    WEnum::Value(zwlr_output_head_v1::AdaptiveSyncState::Disabled) => Some(false),
                    WEnum::Value(zwlr_output_head_v1::AdaptiveSyncState::Enabled)
                    | WEnum::Unknown(_)
                    | WEnum::Value(_) => None,
                };
                let Some(pending) = pending_head(state, configuration, output) else {
                    return;
                };
                match parsed {
                    Some(true) => {
                        pending.adaptive_sync = sweets_config::AdaptiveSyncMode::Always;
                    }
                    Some(false) => {
                        pending.adaptive_sync = sweets_config::AdaptiveSyncMode::Disabled;
                    }
                    None => {
                        pending.invalid = true;
                        head.post_error(
                            zwlr_output_configuration_head_v1::Error::InvalidAdaptiveSyncState,
                            "adaptive sync is unsupported or the requested state is unknown",
                        );
                    }
                }
            }
            _ => unhandled::request(head),
        }
    }
}

fn finish_configuration(
    state: &mut State,
    client_id: ClientId,
    configuration: &Configuration,
    serial: u32,
    apply: bool,
) {
    if serial != state.output_management.serial {
        configuration.cancelled();
        return;
    }
    let Some(client) = state.output_management.clients.get_mut(&client_id) else {
        return;
    };
    let Some(configuration_state) = client.configurations.get_mut(configuration) else {
        return;
    };
    let ConfigurationState::Ongoing(pending) =
        mem::replace(configuration_state, ConfigurationState::Finished)
    else {
        configuration.post_error(
            zwlr_output_configuration_v1::Error::AlreadyUsed,
            "configuration has already been used",
        );
        return;
    };
    let snapshot = state.output_management.snapshot.clone();
    let Some(rules) = rules_for_configuration(&snapshot, pending) else {
        configuration.failed();
        return;
    };
    if state.output_management.pending.len() == MAX_PENDING_REQUESTS {
        configuration.failed();
        return;
    }
    state
        .output_management
        .pending
        .push(OutputManagementRequest {
            apply,
            rules,
            serial,
            response: configuration.clone(),
        });
}

fn pending_head<'a>(
    state: &'a mut State,
    configuration: &Configuration,
    output: &str,
) -> Option<&'a mut PendingHead> {
    state
        .output_management
        .clients
        .values_mut()
        .find_map(|client| client.configurations.get_mut(configuration))
        .and_then(|state| match state {
            ConfigurationState::Ongoing(heads) => heads.get_mut(output),
            ConfigurationState::Finished => None,
        })
}

fn mode_for_resource(state: &State, output: &str, mode: &Mode) -> Option<AdvertisedMode> {
    let data = mode.data::<ModeData>()?;
    if data.output != output {
        return None;
    }
    let advertised = data.mode;
    state
        .output_management
        .snapshot
        .iter()
        .find(|snapshot| snapshot.name == output)?
        .modes
        .contains(&advertised)
        .then_some(advertised)
}

impl Dispatch<Head, HeadData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &Head,
        request: zwlr_output_head_v1::Request,
        _data: &HeadData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_head_v1::Request::Release => {}
            _ => unhandled::request(resource),
        }
    }
}

impl Dispatch<Mode, ModeData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        resource: &Mode,
        request: zwlr_output_mode_v1::Request,
        _data: &ModeData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_mode_v1::Request::Release => {}
            _ => unhandled::request(resource),
        }
    }
}
