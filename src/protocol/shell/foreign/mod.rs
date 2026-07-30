//! Sweets-owned XDG foreign v2 lifecycle.
//!
//! The protocol mechanics are adapted from Smithay's MIT-licensed
//! `wayland::xdg_foreign` implementation at the pinned revision. Sweets owns
//! this narrow copy because Smithay does not notify existing importers when an
//! export is revoked.

use rand::distr::{Alphanumeric, SampleString};
use smithay::{
    reexports::{
        wayland_protocols::xdg::foreign::zv2::server::{
            zxdg_exporter_v2::ZxdgExporterV2, zxdg_imported_v2::ZxdgImportedV2,
            zxdg_importer_v2::ZxdgImporterV2,
        },
        wayland_server::{
            DisplayHandle, Resource, backend::GlobalId, protocol::wl_surface::WlSurface,
        },
    },
    wayland::{
        compositor,
        shell::xdg::{XdgShellHandler, XdgToplevelSurfaceData},
    },
};
use tracing::error;

use super::State;

mod dispatch;
mod ledger;

use ledger::{Export, Ledger};

pub(in crate::protocol) struct XdgExportedData {
    handle: String,
}

pub(in crate::protocol) struct XdgImportedData {
    handle: String,
}

pub(in crate::protocol) struct XdgForeignState {
    ledger: Ledger<WlSurface, ZxdgImportedV2>,
    handle_prefix: String,
    next_handle: u64,
    _exporter: GlobalId,
    _importer: GlobalId,
}

impl XdgForeignState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        Self {
            ledger: Ledger::default(),
            handle_prefix: Alphanumeric.sample_string(&mut rand::rng(), 16),
            next_handle: 0,
            _exporter: display.create_global::<State, ZxdgExporterV2, _>(1, ()),
            _importer: display.create_global::<State, ZxdgImporterV2, _>(1, ()),
        }
    }

    fn add_export(&mut self, parent: WlSurface) -> String {
        let sequence = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1);
        let handle = format!("{}{:016x}", self.handle_prefix, sequence);
        self.ledger.add_export(handle.clone(), parent);
        handle
    }

    fn add_importer(&mut self, handle: &str, importer: ZxdgImportedV2) -> bool {
        self.ledger.add_importer(handle, importer)
    }

    fn parent_for(&self, handle: &str, importer: &ZxdgImportedV2) -> Option<WlSurface> {
        self.ledger.parent_for(handle, importer)
    }

    fn add_relationship(
        &mut self,
        handle: &str,
        importer: &ZxdgImportedV2,
        child: WlSurface,
    ) -> bool {
        self.ledger.add_relationship(handle, importer, child)
    }

    fn remove_importer(
        &mut self,
        handle: &str,
        importer: &ZxdgImportedV2,
    ) -> Option<(WlSurface, std::collections::HashSet<WlSurface>)> {
        self.ledger.remove_importer(handle, importer)
    }

    fn revoke(&mut self, handle: &str) -> Option<Export<WlSurface, ZxdgImportedV2>> {
        self.ledger.revoke(handle)
    }
}

fn set_parent(child: &WlSurface, parent: &WlSurface) -> Result<bool, ()> {
    if !smithay::wayland::shell::is_valid_parent(child, parent) {
        return Err(());
    }
    compositor::with_states(child, |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>().ok_or(())?;
        let Ok(mut role) = data.lock() else {
            error!(surface = ?child.id(), "XDG toplevel role lock is poisoned");
            return Err(());
        };
        let changed = role.parent.as_ref() != Some(parent);
        role.parent = Some(parent.clone());
        Ok(changed)
    })
}

fn clear_parent(child: &WlSurface, parent: &WlSurface) -> bool {
    compositor::with_states(child, |states| {
        let Some(data) = states.data_map.get::<XdgToplevelSurfaceData>() else {
            return false;
        };
        let Ok(mut role) = data.lock() else {
            error!(surface = ?child.id(), "XDG toplevel role lock is poisoned");
            return false;
        };
        if role.parent.as_ref() != Some(parent) {
            return false;
        }
        role.parent = None;
        true
    })
}

fn notify_parent_changed(state: &mut State, child: &WlSurface) {
    let toplevel = state
        .xdg_shell
        .toplevel_surfaces()
        .iter()
        .find(|toplevel| toplevel.wl_surface() == child)
        .cloned();
    if let Some(toplevel) = toplevel {
        XdgShellHandler::parent_changed(state, toplevel);
    }
}

fn clear_relationship(state: &mut State, parent: &WlSurface, child: &WlSurface) {
    if clear_parent(child, parent) {
        notify_parent_changed(state, child);
    }
}

fn finish_revocation(state: &mut State, export: Export<WlSurface, ZxdgImportedV2>) {
    for children in export.relationships.values() {
        for child in children {
            clear_relationship(state, &export.parent, child);
        }
    }
    for importer in export.importers {
        if importer.is_alive() {
            importer.destroyed();
        }
    }
}

impl State {
    pub(in crate::protocol) fn xdg_foreign_surface_destroyed(&mut self, surface: &WlSurface) {
        let revoked = self.xdg_foreign.ledger.revoke_parent(surface);
        self.xdg_foreign.ledger.forget_child(surface);
        for export in revoked {
            finish_revocation(self, export);
        }
    }
}
