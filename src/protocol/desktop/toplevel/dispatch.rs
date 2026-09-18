use smithay::reexports::{
    wayland_protocols::ext::foreign_toplevel_list::v1::server::{
        ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
    },
    wayland_protocols_wlr::foreign_toplevel::v1::server::{
        zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
        zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
    },
    wayland_server::{
        Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, backend::ClientId,
    },
};

use super::{ExtToplevelHandleData, ForeignToplevelGlobalData};
use crate::protocol::{State, security};

impl GlobalDispatch<ExtForeignToplevelListV1, ForeignToplevelGlobalData> for State {
    fn bind(
        state: &mut Self,
        display: &DisplayHandle,
        client: &Client,
        resource: New<ExtForeignToplevelListV1>,
        _global_data: &ForeignToplevelGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let list = data_init.init(resource, ());
        for data in &mut state.foreign_toplevel.toplevels {
            data.add_ext_instance(display, client, &list);
        }
        state.foreign_toplevel.ext_lists.insert(list);
    }

    fn can_view(client: Client, _global_data: &ForeignToplevelGlobalData) -> bool {
        security::client_is_unrestricted(&client)
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ExtForeignToplevelListV1,
        request: ext_foreign_toplevel_list_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_foreign_toplevel_list_v1::Request::Stop => {
                resource.finished();
                state.foreign_toplevel.ext_lists.remove(resource);
            }
            ext_foreign_toplevel_list_v1::Request::Destroy => {}
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ExtForeignToplevelListV1,
        _data: &(),
    ) {
        state.foreign_toplevel.ext_lists.remove(resource);
    }
}

impl Dispatch<ExtForeignToplevelHandleV1, ExtToplevelHandleData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &ExtForeignToplevelHandleV1,
        request: ext_foreign_toplevel_handle_v1::Request,
        _data: &ExtToplevelHandleData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Request::Destroy = request {}
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ExtForeignToplevelHandleV1,
        _data: &ExtToplevelHandleData,
    ) {
        for data in &mut state.foreign_toplevel.toplevels {
            data.ext_instances.remove(resource);
        }
    }
}

impl GlobalDispatch<ZwlrForeignToplevelManagerV1, ForeignToplevelGlobalData> for State {
    fn bind(
        state: &mut Self,
        display: &DisplayHandle,
        client: &Client,
        resource: New<ZwlrForeignToplevelManagerV1>,
        _global_data: &ForeignToplevelGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        let outputs = state
            .outputs
            .iter()
            .map(|output| output.output.clone())
            .collect::<Vec<_>>();
        for data in &mut state.foreign_toplevel.toplevels {
            data.add_wlr_instance(display, client, &manager, &outputs);
        }
        state.foreign_toplevel.wlr_managers.insert(manager);
    }

    fn can_view(client: Client, _global_data: &ForeignToplevelGlobalData) -> bool {
        security::client_is_unrestricted(&client)
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            resource.finished();
            state.foreign_toplevel.wlr_managers.remove(resource);
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ZwlrForeignToplevelManagerV1,
        _data: &(),
    ) {
        state.foreign_toplevel.wlr_managers.remove(resource);
    }
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let surface = state
            .foreign_toplevel
            .toplevels
            .iter()
            .find(|data| {
                data.wlr_instances
                    .iter()
                    .any(|instance| instance.handle == *resource)
            })
            .map(|data| data.snapshot.surface.clone());
        let Some(surface) = surface else {
            return;
        };
        if state.is_session_locked()
            && !matches!(request, zwlr_foreign_toplevel_handle_v1::Request::Destroy)
        {
            return;
        }

        match request {
            zwlr_foreign_toplevel_handle_v1::Request::Activate { .. } => {
                state.activate_from_foreign_toplevel(&surface);
            }
            zwlr_foreign_toplevel_handle_v1::Request::Close => {
                state.close_toplevel_surface(&surface);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetFullscreen { output } => {
                let requested_output = output
                    .as_ref()
                    .and_then(|output| state.output_name_from_resource(output));
                state.set_toplevel_fullscreen(&surface, requested_output.as_deref(), true, false);
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetFullscreen => {
                state.set_toplevel_fullscreen(&surface, None, false, false);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetMaximized => {
                state.set_toplevel_maximized(&surface, true, false);
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetMaximized => {
                state.set_toplevel_maximized(&surface, false, false);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetMinimized => {
                state.set_toplevel_minimized(&surface, true);
            }
            zwlr_foreign_toplevel_handle_v1::Request::UnsetMinimized => {
                state.set_toplevel_minimized(&surface, false);
            }
            zwlr_foreign_toplevel_handle_v1::Request::SetRectangle { .. }
            | zwlr_foreign_toplevel_handle_v1::Request::Destroy => {}
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ZwlrForeignToplevelHandleV1,
        _data: &(),
    ) {
        for data in &mut state.foreign_toplevel.toplevels {
            data.wlr_instances
                .retain(|instance| instance.handle != *resource);
        }
    }
}
