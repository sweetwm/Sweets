use std::{
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read},
};

use smithay::{
    output::Output,
    reexports::{
        rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl},
        wayland_protocols_wlr::gamma_control::v1::server::{
            zwlr_gamma_control_manager_v1, zwlr_gamma_control_v1,
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, backend::ClientId,
        },
    },
};
use tracing::warn;

use super::{State, security};
use crate::{
    backend::OutputHeadSnapshot,
    protocol::{client_file::read_client_file, unhandled},
};

const VERSION: u32 = 1;
const MAX_GAMMA_SIZE: u32 = 65_536;
const MAX_ACTIVE_CONTROLS: usize = 32;
const MAX_PENDING_REQUESTS: usize = 32;

type Manager = zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
type Control = zwlr_gamma_control_v1::ZwlrGammaControlV1;

pub(in crate::protocol) struct GammaControlState {
    controls: HashMap<String, Control>,
    sizes: HashMap<String, u32>,
    pending: Vec<GammaRequest>,
}

pub(in crate::protocol) struct ControlData {
    output_name: String,
    gamma_size: u32,
}

pub(crate) struct GammaRequest {
    pub(crate) output_name: String,
    pub(crate) ramp: Option<Vec<u16>>,
    response: Option<Control>,
}

impl GammaRequest {
    pub(crate) fn failed(self) {
        if let Some(control) = self.response {
            control.failed();
        }
    }

    pub(crate) fn is_set(&self) -> bool {
        self.ramp.is_some()
    }
}

impl GammaControlState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, Manager, _>(VERSION, ());
        Self {
            controls: HashMap::new(),
            sizes: HashMap::new(),
            pending: Vec::new(),
        }
    }

    fn suspend(&mut self) {
        self.sizes.clear();
        self.pending.clear();
        for (_, control) in std::mem::take(&mut self.controls) {
            control.failed();
        }
    }

    fn discard_pending(&mut self) {
        for request in std::mem::take(&mut self.pending) {
            self.controls.remove(&request.output_name);
            request.failed();
        }
    }
}

impl State {
    pub(crate) fn sync_gamma_outputs(&mut self, snapshot: &[OutputHeadSnapshot]) {
        let sizes = snapshot
            .iter()
            .filter(|output| output.enabled)
            .filter_map(|output| {
                output
                    .gamma_size
                    .filter(|size| *size != 0 && *size <= MAX_GAMMA_SIZE)
                    .map(|size| (output.name.clone(), size))
            })
            .take(MAX_ACTIVE_CONTROLS)
            .collect::<HashMap<_, _>>();
        let retired = self
            .gamma_control
            .controls
            .keys()
            .filter(|name| self.gamma_control.sizes.get(*name) != sizes.get(*name))
            .cloned()
            .collect::<Vec<_>>();
        for output_name in retired {
            if let Some(control) = self.gamma_control.controls.remove(&output_name) {
                control.failed();
                queue_gamma(&mut self.gamma_control, output_name, None, None);
            }
        }
        self.gamma_control.sizes = sizes;
    }

    pub(crate) fn suspend_gamma_controls(&mut self) {
        self.gamma_control.suspend();
    }

    pub(crate) fn discard_pending_gamma_requests(&mut self) {
        self.gamma_control.discard_pending();
    }

    pub(crate) fn retire_gamma_controls(&mut self, output_names: &[String]) {
        self.gamma_control
            .pending
            .retain(|request| !output_names.contains(&request.output_name));
        for output_name in output_names {
            if let Some(control) = self.gamma_control.controls.remove(output_name) {
                control.failed();
            }
        }
    }

    pub(crate) fn take_gamma_requests(&mut self) -> Vec<GammaRequest> {
        std::mem::take(&mut self.gamma_control.pending)
    }

    pub(crate) fn forget_gamma_control(&mut self, output_name: &str) {
        self.gamma_control.controls.remove(output_name);
    }
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        manager: New<Manager>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _data: &()) -> bool {
        security::client_may_use(&client, sweets_config::PermissionProtocol::GammaControl)
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &Manager,
        request: zwlr_gamma_control_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } => {
                let output_name = Output::from_resource(&output).and_then(|output| {
                    state
                        .outputs
                        .iter()
                        .any(|registered| registered.output == output)
                        .then(|| output.name())
                });
                let gamma_size = output_name
                    .as_ref()
                    .and_then(|name| state.gamma_control.sizes.get(name))
                    .copied();
                let available = output_name.as_ref().is_some_and(|name| {
                    state.gamma_control.controls.len() < MAX_ACTIVE_CONTROLS
                        && !state.gamma_control.controls.contains_key(name)
                });
                let Some((output_name, gamma_size)) =
                    output_name.zip(gamma_size).filter(|_| available)
                else {
                    data_init
                        .init(
                            id,
                            ControlData {
                                output_name: String::new(),
                                gamma_size: 0,
                            },
                        )
                        .failed();
                    return;
                };
                let control = data_init.init(
                    id,
                    ControlData {
                        output_name: output_name.clone(),
                        gamma_size,
                    },
                );
                control.gamma_size(gamma_size);
                state.gamma_control.controls.insert(output_name, control);
            }
            zwlr_gamma_control_manager_v1::Request::Destroy => {}
            _ => unhandled::request(manager),
        }
    }
}

impl Dispatch<Control, ControlData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        control: &Control,
        request: zwlr_gamma_control_v1::Request,
        data: &ControlData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_gamma_control_v1::Request::SetGamma { fd } => {
                let is_current = state
                    .gamma_control
                    .controls
                    .get(&data.output_name)
                    .is_some_and(|current| current == control);
                if !is_current {
                    return;
                }
                let gamma_size = data.gamma_size;
                let ramp =
                    read_client_file(File::from(fd), move |file| read_gamma(file, gamma_size));
                match ramp {
                    Ok(ramp) => {
                        queue_gamma(
                            &mut state.gamma_control,
                            data.output_name.clone(),
                            Some(ramp),
                            Some(control.clone()),
                        );
                    }
                    Err(error) => {
                        warn!(
                            output = data.output_name,
                            %error,
                            "rejected invalid or incomplete gamma table"
                        );
                        fail_control(state, control, &data.output_name);
                    }
                }
            }
            zwlr_gamma_control_v1::Request::Destroy => {}
            _ => unhandled::request(control),
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &Control, data: &ControlData) {
        if state
            .gamma_control
            .controls
            .get(&data.output_name)
            .is_some_and(|control| control == resource)
        {
            state.gamma_control.controls.remove(&data.output_name);
            queue_gamma(
                &mut state.gamma_control,
                data.output_name.clone(),
                None,
                None,
            );
        }
    }
}

fn fail_control(state: &mut State, control: &Control, output_name: &str) {
    control.failed();
    state.gamma_control.controls.remove(output_name);
    queue_gamma(&mut state.gamma_control, output_name.to_owned(), None, None);
}

fn queue_gamma(
    state: &mut GammaControlState,
    output_name: String,
    ramp: Option<Vec<u16>>,
    response: Option<Control>,
) {
    state
        .pending
        .retain(|pending| pending.output_name != output_name);
    if state.pending.len() == MAX_PENDING_REQUESTS {
        if let Some(control) = response {
            control.failed();
        }
        state.controls.remove(&output_name);
        return;
    }
    state.pending.push(GammaRequest {
        output_name,
        ramp,
        response,
    });
}

fn read_gamma(mut file: File, gamma_size: u32) -> std::io::Result<Vec<u16>> {
    if gamma_size == 0 || gamma_size > MAX_GAMMA_SIZE {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "gamma size is outside supported bounds",
        ));
    }
    let flags = fcntl_getfl(&file)?;
    fcntl_setfl(&file, flags | OFlags::NONBLOCK)?;
    let byte_count = usize::try_from(gamma_size)
        .ok()
        .and_then(|size| size.checked_mul(6))
        .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidInput, "gamma size overflow"))?;
    let mut bytes = vec![0; byte_count + 1];
    let mut filled = 0;
    loop {
        match file.read(&mut bytes[filled..]) {
            Ok(0) => break,
            Ok(count) => {
                filled += count;
                if filled == bytes.len() {
                    break;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    if filled != byte_count {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "gamma table has an incorrect byte length",
        ));
    }
    bytes.truncate(byte_count);
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| u16::from_ne_bytes(*bytes))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{GammaControlState, GammaRequest};

    fn state_with_pending_request() -> GammaControlState {
        GammaControlState {
            controls: HashMap::new(),
            sizes: HashMap::from([("DP-1".to_owned(), 256)]),
            pending: vec![GammaRequest {
                output_name: "DP-1".to_owned(),
                ramp: Some(vec![0; 256 * 3]),
                response: None,
            }],
        }
    }

    #[test]
    fn session_suspend_withdraws_outputs_and_discards_pending_requests() {
        let mut state = state_with_pending_request();

        state.suspend();

        assert!(state.controls.is_empty());
        assert!(state.sizes.is_empty());
        assert!(state.pending.is_empty());
    }

    #[test]
    fn inactive_request_cleanup_drops_queued_backend_work() {
        let mut state = state_with_pending_request();

        state.discard_pending();

        assert!(state.pending.is_empty());
        assert_eq!(state.sizes.get("DP-1"), Some(&256));
    }
}
