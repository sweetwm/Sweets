use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
};

use rand::distr::{Alphanumeric, SampleString};
use smithay::{
    output::Output,
    reexports::{
        wayland_protocols::ext::foreign_toplevel_list::v1::server::{
            ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
            ext_foreign_toplevel_list_v1::ExtForeignToplevelListV1,
        },
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
            zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
        },
        wayland_server::{Client, DisplayHandle, Resource, protocol::wl_output::WlOutput},
    },
};
use tracing::debug;

use super::{State, output_for_snapshot, toplevel_state};
use crate::shell::ToplevelSnapshot;

const RANDOM_PREFIX_LENGTH: usize = 16;
static IDENTIFIER_SEQUENCE: AtomicU64 = AtomicU64::new(1);

pub(in crate::protocol) struct ToplevelData {
    pub(in crate::protocol) identifier: String,
    pub(in crate::protocol) snapshot: ToplevelSnapshot,
    pub(in crate::protocol) ext_instances: HashSet<ExtForeignToplevelHandleV1>,
    pub(in crate::protocol) wlr_instances: Vec<WlrToplevelInstance>,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::protocol) struct ExtToplevelHandleData {
    pub(in crate::protocol) view_id: crate::desktop::ViewId,
}

pub(in crate::protocol) struct WlrToplevelInstance {
    pub(in crate::protocol) handle: ZwlrForeignToplevelHandleV1,
    pub(in crate::protocol) outputs: Vec<WlOutput>,
}

impl ToplevelData {
    pub(in crate::protocol) fn new(snapshot: ToplevelSnapshot) -> Self {
        let random = Alphanumeric.sample_string(&mut rand::rng(), RANDOM_PREFIX_LENGTH);
        let sequence = IDENTIFIER_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self {
            identifier: format!("{random}{sequence:016x}"),
            snapshot,
            ext_instances: HashSet::new(),
            wlr_instances: Vec::new(),
        }
    }

    pub(in crate::protocol) fn add_ext_instance(
        &mut self,
        display: &DisplayHandle,
        client: &Client,
        list: &ExtForeignToplevelListV1,
    ) {
        let Ok(handle) = client.create_resource::<ExtForeignToplevelHandleV1, _, State>(
            display,
            list.version(),
            ExtToplevelHandleData {
                view_id: self.snapshot.id,
            },
        ) else {
            debug!("failed to create ext foreign-toplevel handle resource");
            return;
        };
        list.toplevel(&handle);
        handle.identifier(self.identifier.clone());
        if let Some(title) = &self.snapshot.title {
            handle.title(title.clone());
        }
        if let Some(app_id) = &self.snapshot.app_id {
            handle.app_id(app_id.clone());
        }
        handle.done();
        self.ext_instances.insert(handle);
    }

    pub(in crate::protocol) fn add_wlr_instance(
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
        self.wlr_instances.push(WlrToplevelInstance {
            handle,
            outputs: entered,
        });
    }
}
