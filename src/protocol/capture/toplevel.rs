use smithay::{
    reexports::{
        wayland_protocols::ext::{
            foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
            image_capture_source::v1::server::{
                ext_foreign_toplevel_image_capture_source_manager_v1::{
                    self, ExtForeignToplevelImageCaptureSourceManagerV1,
                },
                ext_image_capture_source_v1::ExtImageCaptureSourceV1,
            },
        },
        wayland_server::{
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    wayland::image_capture_source::{ImageCaptureSource, ImageCaptureSourceData},
};
use tracing::{debug, info};

use super::modern::ModernView;
use crate::protocol::{State, desktop::toplevel::ExtToplevelHandleData, security};

const VERSION: u32 = 1;

pub(in crate::protocol) struct ViewCaptureSourceGlobalData;

pub(in crate::protocol) fn create_global(display: &DisplayHandle) {
    display.create_global::<State, ExtForeignToplevelImageCaptureSourceManagerV1, _>(
        VERSION,
        ViewCaptureSourceGlobalData,
    );
}

impl GlobalDispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ViewCaptureSourceGlobalData>
    for State
{
    fn bind(
        _state: &mut Self,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ExtForeignToplevelImageCaptureSourceManagerV1>,
        _global_data: &ViewCaptureSourceGlobalData,
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(resource, ());
    }

    fn can_view(client: Client, _global_data: &ViewCaptureSourceGlobalData) -> bool {
        security::client_may_use(&client, sweets_config::PermissionProtocol::Screencopy)
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        _resource: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: ext_foreign_toplevel_image_capture_source_manager_v1::Request,
        _data: &(),
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_foreign_toplevel_image_capture_source_manager_v1::Request::CreateSource {
                source,
                toplevel_handle,
            } => create_source(state, client, source, &toplevel_handle, data_init),
            ext_foreign_toplevel_image_capture_source_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

fn create_source(
    state: &mut State,
    client: &Client,
    source: New<ExtImageCaptureSourceV1>,
    handle: &ExtForeignToplevelHandleV1,
    data_init: &mut DataInit<'_, State>,
) {
    let capture_source = ImageCaptureSource::new();
    let source_resource = data_init.init(
        source,
        ImageCaptureSourceData {
            source: capture_source.clone(),
        },
    );
    capture_source.add_instance(&source_resource);

    let view_id = handle
        .client()
        .filter(|owner| owner == client)
        .and_then(|_| handle.data::<ExtToplevelHandleData>())
        .map(|data| data.view_id)
        .filter(|view_id| {
            state.foreign_toplevel.view_for_ext_handle(handle) == Some(*view_id)
                && state.capture_target_for_view(*view_id).is_some()
        });
    if let Some(view_id) = view_id {
        capture_source
            .user_data()
            .insert_if_missing(|| ModernView(view_id));
        info!(
            ?view_id,
            source_id = capture_source.id(),
            "created managed-window image capture source"
        );
    } else {
        debug!(
            source_id = capture_source.id(),
            "created unavailable image capture source for stale or foreign toplevel handle"
        );
    }
}
