mod dispatch;

use std::collections::HashSet;

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        },
        wayland_server::{
            Client, DisplayHandle, Resource,
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
};
use tracing::{debug, info};

use super::State;
use crate::shell::ToplevelSnapshot;

const VERSION: u32 = 3;

pub(super) struct ForeignToplevelManagerState {
    display: DisplayHandle,
    managers: HashSet<ZwlrForeignToplevelManagerV1>,
    toplevels: Vec<ToplevelData>,
}

struct ToplevelData {
    snapshot: ToplevelSnapshot,
    instances: Vec<ToplevelInstance>,
}

struct ToplevelInstance {
    handle: ZwlrForeignToplevelHandleV1,
    outputs: Vec<WlOutput>,
}

pub(super) struct ForeignToplevelGlobalData;

impl ForeignToplevelManagerState {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, ZwlrForeignToplevelManagerV1, _>(
            VERSION,
            ForeignToplevelGlobalData,
        );
        Self {
            display: display.clone(),
            managers: HashSet::new(),
            toplevels: Vec::new(),
        }
    }

    pub(super) fn refresh(&mut self, outputs: &[Output], snapshots: Vec<ToplevelSnapshot>) {
        self.toplevels.retain(|data| {
            if snapshots
                .iter()
                .any(|snapshot| snapshot.surface == data.snapshot.surface)
            {
                return true;
            }
            for instance in &data.instances {
                instance.handle.closed();
            }
            false
        });

        for snapshot in snapshots {
            let Some(index) = self
                .toplevels
                .iter()
                .position(|data| data.snapshot.surface == snapshot.surface)
            else {
                let mut data = ToplevelData {
                    snapshot,
                    instances: Vec::new(),
                };
                for manager in &self.managers {
                    if let Some(client) = manager.client() {
                        data.add_instance(&self.display, &client, manager, outputs);
                    }
                }
                self.toplevels.push(data);
                continue;
            };
            self.refresh_toplevel(index, snapshot, outputs);
        }
    }

    pub(super) fn output_bound(&mut self, output: &Output, wl_output: &WlOutput) {
        let Some(client) = wl_output.client() else {
            return;
        };
        for data in &mut self.toplevels {
            if data.snapshot.output_name.as_deref() != Some(output.name().as_str()) {
                continue;
            }
            for instance in &mut data.instances {
                if instance.handle.client().as_ref() != Some(&client) {
                    continue;
                }
                instance.handle.output_enter(wl_output);
                instance.handle.done();
                instance.outputs.push(wl_output.clone());
            }
        }
    }

    fn refresh_toplevel(&mut self, index: usize, snapshot: ToplevelSnapshot, outputs: &[Output]) {
        let data = &mut self.toplevels[index];
        let title_changed = data.snapshot.title != snapshot.title;
        let app_id_changed = data.snapshot.app_id != snapshot.app_id;
        let active_changed = data.snapshot.active != snapshot.active;
        let maximized_changed = data.snapshot.maximized != snapshot.maximized;
        let minimized_changed = data.snapshot.minimized != snapshot.minimized;
        let fullscreen_changed = data.snapshot.fullscreen != snapshot.fullscreen;
        let output_changed = data.snapshot.output_name != snapshot.output_name;
        if !title_changed
            && !app_id_changed
            && !active_changed
            && !maximized_changed
            && !minimized_changed
            && !fullscreen_changed
            && !output_changed
        {
            return;
        }

        data.snapshot = snapshot;
        for instance in &mut data.instances {
            if title_changed && let Some(title) = &data.snapshot.title {
                instance.handle.title(title.clone());
            }
            if app_id_changed && let Some(app_id) = &data.snapshot.app_id {
                instance.handle.app_id(app_id.clone());
            }
            if active_changed || maximized_changed || minimized_changed || fullscreen_changed {
                instance.handle.state(toplevel_state(
                    data.snapshot.active,
                    data.snapshot.maximized,
                    data.snapshot.minimized,
                    data.snapshot.fullscreen,
                ));
            }
            if output_changed {
                for output in instance.outputs.drain(..) {
                    instance.handle.output_leave(&output);
                }
                if let Some(output) = output_for_snapshot(outputs, &data.snapshot)
                    && let Some(client) = instance.handle.client()
                {
                    for wl_output in output.client_outputs(&client) {
                        instance.handle.output_enter(&wl_output);
                        instance.outputs.push(wl_output);
                    }
                }
            }
            instance.handle.done();
        }
    }
}

impl ToplevelData {
    fn add_instance(
        &mut self,
        display: &DisplayHandle,
        client: &Client,
        manager: &ZwlrForeignToplevelManagerV1,
        outputs: &[Output],
    ) {
        let Ok(handle) = client.create_resource::<ZwlrForeignToplevelHandleV1, _, State>(
            display,
            manager.version(),
            (),
        ) else {
            debug!("failed to create wlr foreign-toplevel handle resource");
            return;
        };
        manager.toplevel(&handle);
        if let Some(title) = &self.snapshot.title {
            handle.title(title.clone());
        }
        if let Some(app_id) = &self.snapshot.app_id {
            handle.app_id(app_id.clone());
        }
        handle.state(toplevel_state(
            self.snapshot.active,
            self.snapshot.maximized,
            self.snapshot.minimized,
            self.snapshot.fullscreen,
        ));

        let mut entered = Vec::new();
        if let Some(output) = output_for_snapshot(outputs, &self.snapshot) {
            for wl_output in output.client_outputs(client) {
                handle.output_enter(&wl_output);
                entered.push(wl_output);
            }
        }
        handle.done();
        self.instances.push(ToplevelInstance {
            handle,
            outputs: entered,
        });
    }
}

fn output_for_snapshot<'a>(
    outputs: &'a [Output],
    snapshot: &ToplevelSnapshot,
) -> Option<&'a Output> {
    let name = snapshot.output_name.as_deref()?;
    outputs.iter().find(|output| output.name() == name)
}

fn toplevel_state(active: bool, maximized: bool, minimized: bool, fullscreen: bool) -> Vec<u8> {
    [
        active.then_some(zwlr_foreign_toplevel_handle_v1::State::Activated as u32),
        maximized.then_some(zwlr_foreign_toplevel_handle_v1::State::Maximized as u32),
        minimized.then_some(zwlr_foreign_toplevel_handle_v1::State::Minimized as u32),
        fullscreen.then_some(zwlr_foreign_toplevel_handle_v1::State::Fullscreen as u32),
    ]
    .into_iter()
    .flatten()
    .flat_map(u32::to_ne_bytes)
    .collect()
}

impl State {
    pub(super) fn sync_foreign_toplevel_protocol(&mut self) {
        let outputs = self
            .outputs
            .iter()
            .map(|output| output.output.clone())
            .collect::<Vec<_>>();
        let keyboard_focus = self.keyboard.current_focus();
        let mut snapshots = self.shell.toplevel_snapshots();
        for snapshot in &mut snapshots {
            snapshot.active &= keyboard_focus.as_ref() == Some(&snapshot.surface);
        }
        self.foreign_toplevel.refresh(&outputs, snapshots);
    }

    fn activate_from_foreign_toplevel(&mut self, surface: &WlSurface) {
        if self.is_session_locked() {
            return;
        }
        let (managed, change) = self.shell.activate_toplevel(surface);
        if !managed {
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        self.apply_keyboard_focus(change);
        self.sync_workspace_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
        info!(
            surface = ?surface.id(),
            "activated XDG toplevel through foreign-toplevel control"
        );
    }
}
