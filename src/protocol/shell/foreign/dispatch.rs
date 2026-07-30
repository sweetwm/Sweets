use smithay::{
    reexports::{
        wayland_protocols::xdg::foreign::zv2::server::{
            zxdg_exported_v2::{self, ZxdgExportedV2},
            zxdg_exporter_v2::{self, ZxdgExporterV2},
            zxdg_imported_v2::{self, ZxdgImportedV2},
            zxdg_importer_v2::{self, ZxdgImporterV2},
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
            backend::ClientId,
        },
    },
    wayland::{compositor, shell::xdg::XDG_TOPLEVEL_ROLE},
};

use super::{
    State, XdgExportedData, XdgImportedData, clear_relationship, finish_revocation,
    notify_parent_changed, set_parent,
};

impl GlobalDispatch<ZxdgExporterV2, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgExporterV2>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZxdgExporterV2, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZxdgExporterV2,
        request: zxdg_exporter_v2::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zxdg_exporter_v2::Request::ExportToplevel { id, surface } = request {
            if compositor::get_role(&surface) != Some(XDG_TOPLEVEL_ROLE) {
                resource.post_error(
                    zxdg_exporter_v2::Error::InvalidSurface,
                    "exported surface is not an XDG toplevel",
                );
                return;
            }
            let handle = state.xdg_foreign.add_export(surface);
            let exported = data_init.init(
                id,
                XdgExportedData {
                    handle: handle.clone(),
                },
            );
            exported.handle(handle);
        }
    }
}

impl Dispatch<ZxdgExportedV2, XdgExportedData> for State {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _resource: &ZxdgExportedV2,
        _request: zxdg_exported_v2::Request,
        _data: &XdgExportedData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        _resource: &ZxdgExportedV2,
        data: &XdgExportedData,
    ) {
        if let Some(export) = state.xdg_foreign.revoke(&data.handle) {
            finish_revocation(state, export);
        }
    }
}

impl GlobalDispatch<ZxdgImporterV2, ()> for State {
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZxdgImporterV2>,
        _global_data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZxdgImporterV2, ()> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        _resource: &ZxdgImporterV2,
        request: zxdg_importer_v2::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let zxdg_importer_v2::Request::ImportToplevel { id, handle } = request {
            let imported = data_init.init(
                id,
                XdgImportedData {
                    handle: handle.clone(),
                },
            );
            if !state.xdg_foreign.add_importer(&handle, imported.clone()) {
                imported.destroyed();
            }
        }
    }
}

impl Dispatch<ZxdgImportedV2, XdgImportedData> for State {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZxdgImportedV2,
        request: zxdg_imported_v2::Request,
        data: &XdgImportedData,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let zxdg_imported_v2::Request::SetParentOf { surface: child } = request else {
            return;
        };
        let Some(parent) = state.xdg_foreign.parent_for(&data.handle, resource) else {
            return;
        };
        let Ok(changed) = set_parent(&child, &parent) else {
            resource.post_error(
                zxdg_imported_v2::Error::InvalidSurface,
                "child surface is not a valid XDG toplevel",
            );
            return;
        };
        if !state
            .xdg_foreign
            .add_relationship(&data.handle, resource, child.clone())
        {
            return;
        }
        if changed {
            notify_parent_changed(state, &child);
        }
    }

    fn destroyed(
        state: &mut Self,
        _client: ClientId,
        resource: &ZxdgImportedV2,
        data: &XdgImportedData,
    ) {
        let relationship = state.xdg_foreign.remove_importer(&data.handle, resource);
        if let Some((parent, children)) = relationship {
            for child in children {
                clear_relationship(state, &parent, &child);
            }
        }
    }
}
