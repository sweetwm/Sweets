use smithay::{
    output::{Output, WeakOutput},
    reexports::{
        wayland_protocols_wlr::output_power_management::v1::server::{
            zwlr_output_power_manager_v1::{self, ZwlrOutputPowerManagerV1},
            zwlr_output_power_v1::{self, ZwlrOutputPowerV1},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
            backend::ClientId,
        },
    },
};

use super::{MAX_POWER_CONTROLS, OutputPowerData, State, send_mode};
use crate::protocol::security;

impl GlobalDispatch<ZwlrOutputPowerManagerV1, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputPowerManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, _global_data: &()) -> bool {
        security::client_is_unrestricted(&client)
    }
}

impl Dispatch<ZwlrOutputPowerManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &ZwlrOutputPowerManagerV1,
        request: zwlr_output_power_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } => {
                let active = Output::from_resource(&output).filter(|output| {
                    state
                        .outputs
                        .iter()
                        .any(|registered| registered.output == *output)
                });
                let data = active.as_ref().map_or_else(
                    || OutputPowerData {
                        output: None,
                        output_name: String::new(),
                    },
                    |output| OutputPowerData {
                        output: Some(output.downgrade()),
                        output_name: output.name(),
                    },
                );
                let output_name = data.output_name.clone();
                let control = data_init.init(id, data);
                if active.is_none() || state.output_power.controls.len() == MAX_POWER_CONTROLS {
                    control.failed();
                    return;
                }
                let powered = state.output_power.mode(&output_name).unwrap_or(true);
                send_mode(&control, powered);
                state.output_power.controls.push(control);
            }
            zwlr_output_power_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, OutputPowerData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        control: &ZwlrOutputPowerV1,
        request: zwlr_output_power_v1::Request,
        data: &OutputPowerData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_power_v1::Request::SetMode { mode } => {
                let powered = match mode {
                    WEnum::Value(zwlr_output_power_v1::Mode::On) => true,
                    WEnum::Value(zwlr_output_power_v1::Mode::Off) => false,
                    WEnum::Unknown(raw) => {
                        control.post_error(
                            zwlr_output_power_v1::Error::InvalidMode,
                            format!("invalid output power mode {raw}"),
                        );
                        return;
                    }
                    WEnum::Value(_) => {
                        control.post_error(
                            zwlr_output_power_v1::Error::InvalidMode,
                            "unsupported output power mode",
                        );
                        return;
                    }
                };
                let active = data
                    .output
                    .as_ref()
                    .and_then(WeakOutput::upgrade)
                    .is_some_and(|output| {
                        state
                            .outputs
                            .iter()
                            .any(|registered| registered.output == output)
                    });
                if !active || !state.output_power.queue(data.output_name.clone(), powered) {
                    control.failed();
                    state.output_power.controls.retain(|known| known != control);
                }
            }
            zwlr_output_power_v1::Request::Destroy => {}
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ZwlrOutputPowerV1,
        _data: &OutputPowerData,
    ) {
        state
            .output_power
            .controls
            .retain(|control| control != resource);
    }
}
