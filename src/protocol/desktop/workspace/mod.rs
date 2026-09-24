mod dispatch;

use std::{collections::HashMap, mem};

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::workspace::v1::server::{
            ext_workspace_group_handle_v1::{self, ExtWorkspaceGroupHandleV1},
            ext_workspace_handle_v1::{self, ExtWorkspaceHandleV1},
            ext_workspace_manager_v1::ExtWorkspaceManagerV1,
        },
        wayland_server::{Client, DisplayHandle, Resource, protocol::wl_output::WlOutput},
    },
};
use tracing::debug;

use super::State;
use crate::desktop::{WorkspaceId, WorkspaceSnapshot};

const VERSION: u32 = 1;

pub(in crate::protocol) struct WorkspaceManagerState {
    display: DisplayHandle,
    managers: HashMap<ExtWorkspaceManagerV1, Vec<WorkspaceId>>,
    groups: Vec<WorkspaceGroupData>,
    workspaces: Vec<WorkspaceData>,
}

struct WorkspaceGroupData {
    output: Output,
    instances: Vec<ExtWorkspaceGroupHandleV1>,
}

struct WorkspaceData {
    snapshot: WorkspaceSnapshot,
    instances: Vec<ExtWorkspaceHandleV1>,
}

pub(in crate::protocol) struct WorkspaceGlobalData;

impl WorkspaceManagerState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, ExtWorkspaceManagerV1, _>(VERSION, WorkspaceGlobalData);
        Self {
            display: display.clone(),
            managers: HashMap::new(),
            groups: Vec::new(),
            workspaces: Vec::new(),
        }
    }

    pub(in crate::protocol) fn refresh(
        &mut self,
        outputs: &[Output],
        snapshots: Vec<WorkspaceSnapshot>,
    ) {
        let mut changed = self.remove_missing_groups(outputs);
        changed |= self.remove_missing_workspaces(&snapshots);

        for snapshot in snapshots {
            changed |= self.refresh_workspace(snapshot);
        }

        for output in outputs {
            if self.groups.iter().any(|group| group.output == *output) {
                continue;
            }
            self.add_group(output.clone());
            changed = true;
        }

        if changed {
            for manager in self.managers.keys() {
                manager.done();
            }
        }
    }

    fn remove_missing_workspaces(&mut self, snapshots: &[WorkspaceSnapshot]) -> bool {
        let mut changed = false;
        let mut retained = Vec::with_capacity(self.workspaces.len());
        for workspace in mem::take(&mut self.workspaces) {
            if snapshots
                .iter()
                .any(|snapshot| snapshot.id == workspace.snapshot.id)
            {
                retained.push(workspace);
                continue;
            }
            self.send_membership(&workspace, false);
            for instance in &workspace.instances {
                instance.removed();
            }
            for actions in self.managers.values_mut() {
                actions.retain(|workspace_id| *workspace_id != workspace.snapshot.id);
            }
            changed = true;
        }
        self.workspaces = retained;
        changed
    }

    pub(in crate::protocol) fn output_bound(&mut self, output: &Output, wl_output: &WlOutput) {
        let Some(client) = wl_output.client() else {
            return;
        };
        let Some(group) = self.groups.iter().find(|group| group.output == *output) else {
            return;
        };
        let mut sent = false;
        for instance in &group.instances {
            if instance.client().as_ref() == Some(&client) {
                instance.output_enter(wl_output);
                sent = true;
            }
        }
        if sent {
            for manager in self.managers.keys() {
                if manager.client().as_ref() == Some(&client) {
                    manager.done();
                }
            }
        }
    }

    fn remove_missing_groups(&mut self, outputs: &[Output]) -> bool {
        let mut changed = false;
        self.groups.retain(|group| {
            if outputs.contains(&group.output) {
                return true;
            }
            for instance in &group.instances {
                let Some(manager) = instance.data::<ExtWorkspaceManagerV1>() else {
                    continue;
                };
                for workspace in &self.workspaces {
                    if workspace.snapshot.output_name.as_deref()
                        != Some(group.output.name().as_str())
                    {
                        continue;
                    }
                    for handle in &workspace.instances {
                        if handle.data::<ExtWorkspaceManagerV1>() == Some(manager) {
                            instance.workspace_leave(handle);
                        }
                    }
                }
                instance.removed();
            }
            changed = true;
            false
        });
        changed
    }

    fn refresh_workspace(&mut self, snapshot: WorkspaceSnapshot) -> bool {
        let Some(index) = self
            .workspaces
            .iter()
            .position(|workspace| workspace.snapshot.id == snapshot.id)
        else {
            let mut data = WorkspaceData {
                snapshot,
                instances: Vec::new(),
            };
            for manager in self.managers.keys() {
                if let Some(client) = manager.client() {
                    let _ = data.add_instance(&self.display, &client, manager);
                }
            }
            self.send_membership(&data, true);
            self.workspaces.push(data);
            self.workspaces
                .sort_by_key(|workspace| workspace.snapshot.id.number());
            return true;
        };

        let output_changed = self.workspaces[index].snapshot.output_name != snapshot.output_name;
        let state_changed = self.workspaces[index].snapshot.active != snapshot.active
            || self.workspaces[index].snapshot.urgent != snapshot.urgent;
        let name_changed = self.workspaces[index].snapshot.name != snapshot.name;
        if !output_changed && !state_changed && !name_changed {
            return false;
        }

        if output_changed {
            self.send_membership(&self.workspaces[index], false);
        }
        self.workspaces[index].snapshot = snapshot;
        if output_changed {
            self.send_membership(&self.workspaces[index], true);
        }
        if name_changed {
            for instance in &self.workspaces[index].instances {
                instance.name(self.workspaces[index].snapshot.name.clone());
            }
        }
        if state_changed {
            let state = workspace_state(
                self.workspaces[index].snapshot.active,
                self.workspaces[index].snapshot.urgent,
            );
            for instance in &self.workspaces[index].instances {
                instance.state(state);
            }
        }
        true
    }

    fn add_group(&mut self, output: Output) {
        let mut group = WorkspaceGroupData {
            output,
            instances: Vec::new(),
        };
        for manager in self.managers.keys() {
            if let Some(client) = manager.client() {
                let _ = group.add_instance(&self.display, &client, manager);
            }
        }
        for instance in &group.instances {
            let Some(manager) = instance.data::<ExtWorkspaceManagerV1>() else {
                continue;
            };
            for workspace in &self.workspaces {
                if workspace.snapshot.output_name.as_deref() != Some(group.output.name().as_str()) {
                    continue;
                }
                for handle in &workspace.instances {
                    if handle.data::<ExtWorkspaceManagerV1>() == Some(manager) {
                        instance.workspace_enter(handle);
                    }
                }
            }
        }
        self.groups.push(group);
        self.groups.sort_by_key(|group| group.output.name());
    }

    fn send_membership(&self, workspace: &WorkspaceData, enter: bool) {
        let Some(output_name) = workspace.snapshot.output_name.as_deref() else {
            return;
        };
        let Some(group) = self
            .groups
            .iter()
            .find(|group| group.output.name() == output_name)
        else {
            return;
        };
        for instance in &group.instances {
            let Some(manager) = instance.data::<ExtWorkspaceManagerV1>() else {
                continue;
            };
            for handle in &workspace.instances {
                if handle.data::<ExtWorkspaceManagerV1>() != Some(manager) {
                    continue;
                }
                if enter {
                    instance.workspace_enter(handle);
                } else {
                    instance.workspace_leave(handle);
                }
            }
        }
    }
}

impl State {
    pub(crate) fn sync_workspace_protocol(&mut self) {
        let outputs = self
            .outputs
            .iter()
            .map(|output| output.output.clone())
            .collect::<Vec<_>>();
        let snapshots = self.shell.workspace_snapshots();
        self.workspace_manager.refresh(&outputs, snapshots);
    }
}

impl WorkspaceGroupData {
    fn add_instance(
        &mut self,
        display: &DisplayHandle,
        client: &Client,
        manager: &ExtWorkspaceManagerV1,
    ) -> Option<ExtWorkspaceGroupHandleV1> {
        let Ok(group) = client.create_resource::<ExtWorkspaceGroupHandleV1, _, State>(
            display,
            manager.version(),
            manager.clone(),
        ) else {
            debug!("failed to create ext-workspace group resource");
            return None;
        };
        manager.workspace_group(&group);
        group.capabilities(ext_workspace_group_handle_v1::GroupCapabilities::empty());
        for wl_output in self.output.client_outputs(client) {
            group.output_enter(&wl_output);
        }
        self.instances.push(group.clone());
        Some(group)
    }
}

impl WorkspaceData {
    fn add_instance(
        &mut self,
        display: &DisplayHandle,
        client: &Client,
        manager: &ExtWorkspaceManagerV1,
    ) -> Option<ExtWorkspaceHandleV1> {
        let Ok(workspace) = client.create_resource::<ExtWorkspaceHandleV1, _, State>(
            display,
            manager.version(),
            manager.clone(),
        ) else {
            debug!("failed to create ext-workspace handle resource");
            return None;
        };
        manager.workspace(&workspace);
        let number = self.snapshot.id.number();
        workspace.id(self.snapshot.protocol_id.clone());
        workspace.name(self.snapshot.name.clone());
        workspace.coordinates(
            [0_u32, u32::from(number.saturating_sub(1))]
                .into_iter()
                .flat_map(u32::to_ne_bytes)
                .collect(),
        );
        workspace.state(workspace_state(self.snapshot.active, self.snapshot.urgent));
        workspace.capabilities(ext_workspace_handle_v1::WorkspaceCapabilities::Activate);
        self.instances.push(workspace.clone());
        Some(workspace)
    }
}

fn workspace_state(active: bool, urgent: bool) -> ext_workspace_handle_v1::State {
    let mut state = ext_workspace_handle_v1::State::empty();
    if active {
        state |= ext_workspace_handle_v1::State::Active;
    }
    if urgent {
        state |= ext_workspace_handle_v1::State::Urgent;
    }
    state
}
