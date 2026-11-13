mod dispatch;
mod instance;

use std::collections::HashSet;

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::foreign_toplevel_list::v1::server::ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1,
            zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        },
        wayland_server::{
            DisplayHandle, Resource,
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
};
use tracing::info;

use super::State;
use crate::shell::ToplevelSnapshot;
pub(in crate::protocol) use instance::ExtToplevelHandleData;
use instance::ToplevelData;

const EXT_VERSION: u32 = 1;
const WLR_VERSION: u32 = 3;

pub(in crate::protocol) struct ForeignToplevelManagerState {
    display: DisplayHandle,
    ext_lists: HashSet<ExtForeignToplevelListV1>,
    wlr_managers: HashSet<ZwlrForeignToplevelManagerV1>,
    toplevels: Vec<ToplevelData>,
}

pub(in crate::protocol) struct ForeignToplevelGlobalData;

impl ForeignToplevelManagerState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, ZwlrForeignToplevelManagerV1, _>(
            WLR_VERSION,
            ForeignToplevelGlobalData,
        );
        display.create_global::<State, ExtForeignToplevelListV1, _>(
            EXT_VERSION,
            ForeignToplevelGlobalData,
        );
        Self {
            display: display.clone(),
            ext_lists: HashSet::new(),
            wlr_managers: HashSet::new(),
            toplevels: Vec::new(),
        }
    }

    pub(in crate::protocol) fn refresh(
        &mut self,
        outputs: &[Output],
        snapshots: Vec<ToplevelSnapshot>,
    ) {
        self.toplevels.retain(|data| {
            if snapshots
                .iter()
                .any(|snapshot| snapshot.surface == data.snapshot.surface)
            {
                return true;
            }
            for instance in &data.ext_instances {
                instance.closed();
            }
            for instance in &data.wlr_instances {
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
                let mut data = ToplevelData::new(snapshot);
                for list in &self.ext_lists {
                    if let Some(client) = list.client() {
                        data.add_ext_instance(&self.display, &client, list);
                    }
                }
                for manager in &self.wlr_managers {
                    if let Some(client) = manager.client() {
                        data.add_wlr_instance(&self.display, &client, manager, outputs);
                    }
                }
                self.toplevels.push(data);
                continue;
            };
            self.refresh_toplevel(index, snapshot, outputs);
        }
    }

    pub(in crate::protocol) fn output_bound(&mut self, output: &Output, wl_output: &WlOutput) {
        let Some(client) = wl_output.client() else {
            return;
        };
        for data in &mut self.toplevels {
            if data.snapshot.output_name.as_deref() != Some(output.name().as_str()) {
                continue;
            }
            for instance in &mut data.wlr_instances {
                if instance.handle.client().as_ref() != Some(&client) {
                    continue;
                }
                instance.handle.output_enter(wl_output);
                instance.handle.done();
                instance.outputs.push(wl_output.clone());
            }
        }
    }

    pub(in crate::protocol) fn view_for_ext_handle(
        &self,
        handle: &smithay::reexports::wayland_protocols::ext::foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ) -> Option<crate::desktop::ViewId> {
        self.toplevels.iter().find_map(|data| {
            data.ext_instances
                .contains(handle)
                .then_some(data.snapshot.id)
        })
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
        if title_changed || app_id_changed {
            for instance in &data.ext_instances {
                if title_changed {
                    instance.title(data.snapshot.title.clone().unwrap_or_default());
                }
                if app_id_changed {
                    instance.app_id(data.snapshot.app_id.clone().unwrap_or_default());
                }
                instance.done();
            }
        }
        for instance in &mut data.wlr_instances {
            if title_changed {
                instance
                    .handle
                    .title(data.snapshot.title.clone().unwrap_or_default());
            }
            if app_id_changed {
                instance
                    .handle
                    .app_id(data.snapshot.app_id.clone().unwrap_or_default());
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
    pub(crate) fn ipc_toplevel_identifier(&self, id: crate::desktop::ViewId) -> Option<&str> {
        self.foreign_toplevel
            .toplevels
            .iter()
            .find(|data| data.snapshot.id == id)
            .map(|data| data.identifier.as_str())
    }

    pub(in crate::protocol) fn sync_foreign_toplevel_protocol(&mut self) {
        let outputs = self
            .outputs
            .iter()
            .map(|output| output.output.clone())
            .collect::<Vec<_>>();
        let keyboard_focus = self.keyboard.current_focus();
        let mut snapshots = self.shell.toplevel_snapshots();
        for snapshot in &mut snapshots {
            snapshot.active &= keyboard_focus
                .as_ref()
                .and_then(|focus| focus.wl_surface_owned())
                .as_ref()
                == Some(&snapshot.surface);
        }
        self.foreign_toplevel.refresh(&outputs, snapshots);
        self.sync_view_capture_constraints();
    }

    fn activate_from_foreign_toplevel(&mut self, surface: &WlSurface) {
        if self.is_session_locked() {
            return;
        }
        if let Some(id) = self.shell.keyboard_focus_view(surface)
            && let Some(name) = self.shell.hidden_scratchpad_name(id)
            && !self.scratchpad_action_admitted(&name, sweets_config::ScratchpadAction::Show)
        {
            return;
        }
        let (managed, change) = self
            .shell
            .activate_toplevel(surface, crate::shell::CoverPolicy::Exit);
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
