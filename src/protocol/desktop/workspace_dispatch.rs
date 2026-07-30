use std::mem;

use smithay::reexports::{
    wayland_protocols::ext::workspace::v1::server::{
        ext_workspace_group_handle_v1::{self, ExtWorkspaceGroupHandleV1},
        ext_workspace_handle_v1::{self, ExtWorkspaceHandleV1},
        ext_workspace_manager_v1::{self, ExtWorkspaceManagerV1},
    },
    wayland_server::{
        Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, backend::ClientId,
    },
};

use super::WorkspaceGlobalData;
use crate::protocol::{State, security};

impl GlobalDispatch<ExtWorkspaceManagerV1, WorkspaceGlobalData> for State {
    fn bind(
        state: &mut Self,
        display: &DisplayHandle,
        client: &Client,
        resource: New<ExtWorkspaceManagerV1>,
        _global_data: &WorkspaceGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        let protocol = &mut state.workspace_manager;

        let mut workspaces = Vec::new();
        for workspace in &mut protocol.workspaces {
            if let Some(handle) = workspace.add_instance(display, client, &manager) {
                workspaces.push((workspace.snapshot.output_name.clone(), handle));
            }
        }
        for group in &mut protocol.groups {
            let Some(group_handle) = group.add_instance(display, client, &manager) else {
                continue;
            };
            for (output_name, workspace) in &workspaces {
                if output_name.as_deref() == Some(group.output.name().as_str()) {
                    group_handle.workspace_enter(workspace);
                }
            }
        }
        manager.done();
        protocol.managers.insert(manager, Vec::new());
    }

    fn can_view(client: Client, _global_data: &WorkspaceGlobalData) -> bool {
        security::client_is_unrestricted(&client)
    }
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ExtWorkspaceManagerV1,
        request: ext_workspace_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_workspace_manager_v1::Request::Commit => {
                let actions = state
                    .workspace_manager
                    .managers
                    .get_mut(resource)
                    .map(mem::take)
                    .unwrap_or_default();
                for workspace in actions {
                    state.switch_workspace(workspace);
                }
            }
            ext_workspace_manager_v1::Request::Stop => {
                resource.finished();
                state.workspace_manager.managers.remove(resource);
                for group in &mut state.workspace_manager.groups {
                    group.instances.retain(|instance| {
                        instance.data::<ExtWorkspaceManagerV1>() != Some(resource)
                    });
                }
                for workspace in &mut state.workspace_manager.workspaces {
                    workspace.instances.retain(|instance| {
                        instance.data::<ExtWorkspaceManagerV1>() != Some(resource)
                    });
                }
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ExtWorkspaceManagerV1,
        _data: &(),
    ) {
        state.workspace_manager.managers.remove(resource);
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ExtWorkspaceManagerV1> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ExtWorkspaceHandleV1,
        request: ext_workspace_handle_v1::Request,
        manager: &ExtWorkspaceManagerV1,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let workspace = state
            .workspace_manager
            .workspaces
            .iter()
            .find(|workspace| workspace.instances.contains(resource))
            .map(|workspace| workspace.snapshot.id);
        if let (ext_workspace_handle_v1::Request::Activate, Some(workspace)) = (request, workspace)
            && let Some(actions) = state.workspace_manager.managers.get_mut(manager)
            && !actions.contains(&workspace)
        {
            actions.push(workspace);
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ExtWorkspaceHandleV1,
        _data: &ExtWorkspaceManagerV1,
    ) {
        for workspace in &mut state.workspace_manager.workspaces {
            workspace.instances.retain(|instance| instance != resource);
        }
    }
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ExtWorkspaceManagerV1> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &ExtWorkspaceGroupHandleV1,
        _request: ext_workspace_group_handle_v1::Request,
        _data: &ExtWorkspaceManagerV1,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ExtWorkspaceGroupHandleV1,
        _data: &ExtWorkspaceManagerV1,
    ) {
        for group in &mut state.workspace_manager.groups {
            group.instances.retain(|instance| instance != resource);
        }
    }
}
