//! per-surface descriptions, double-buffered on `wl_surface.commit`

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    reexports::{
        wayland_protocols::wp::color_management::v1::server::{
            wp_color_management_surface_v1::{Error, Request, WpColorManagementSurfaceV1},
            wp_color_manager_v1::{self, RenderIntent, WpColorManagerV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, WEnum, Weak,
            protocol::wl_surface::WlSurface,
        },
    },
    wayland::{
        Dispatch2,
        compositor::{Cacheable, SurfaceData, with_states},
    },
};

use super::{
    super::State,
    description::{DescriptionData, DescriptionRecord},
};

/// the record a commit applies; copied, so destroying the description object changes nothing
#[derive(Clone, Debug, Default)]
struct ColorCachedState(Option<Arc<DescriptionRecord>>);

impl Cacheable for ColorCachedState {
    fn commit(&mut self, _display: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _display: &DisplayHandle) {
        *into = self;
    }
}

/// present once a surface ever had a colour-management object; `true` while one is live
#[derive(Debug, Default)]
struct Attachment(AtomicBool);

/// the description the surface's last commit applied, `None` for plain sRGB
pub(crate) fn committed_description(states: &SurfaceData) -> Option<Arc<DescriptionRecord>> {
    states.data_map.get::<Attachment>()?;
    states
        .cached_state
        .get::<ColorCachedState>()
        .current()
        .0
        .clone()
}

fn set_pending(surface: &WlSurface, record: Option<Arc<DescriptionRecord>>) {
    with_states(surface, |states| {
        let mut cached = states.cached_state.get::<ColorCachedState>();
        let pending = &mut cached.pending().0;
        // the one witness that a client really uses colour management
        if pending.as_ref().map(|current| current.id) != record.as_ref().map(|next| next.id) {
            match &record {
                Some(record) => tracing::info!(
                    tf = ?record.description.tf,
                    primaries = ?record.description.primaries_named,
                    reference = record.description.luminances.reference,
                    "surface set an image description"
                ),
                None => tracing::info!("surface removed its image description"),
            }
        }
        *pending = record;
    });
}

#[derive(Debug)]
pub(super) struct ColorSurfaceData(Mutex<Weak<WlSurface>>);

impl ColorSurfaceData {
    fn surface(&self) -> Option<WlSurface> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
            .ok()
    }
}

impl State {
    pub(super) fn color_surface(
        &mut self,
        _client: &Client,
        manager: &WpColorManagerV1,
        id: New<WpColorManagementSurfaceV1>,
        surface: WlSurface,
        data_init: &mut DataInit<'_, State>,
    ) {
        let exists = with_states(&surface, |states| {
            states
                .data_map
                .get_or_insert_threadsafe(Attachment::default)
                .0
                .swap(true, Ordering::AcqRel)
        });
        let downgraded = surface.downgrade();
        data_init.init(id, ColorSurfaceData(Mutex::new(downgraded)));
        if exists {
            manager.post_error(
                wp_color_manager_v1::Error::SurfaceExists,
                "wl_surface already has a colour-management surface",
            );
        }
    }
}

impl Dispatch2<WpColorManagementSurfaceV1, State> for ColorSurfaceData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        resource: &WpColorManagementSurfaceV1,
        request: Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        let surface = self.surface();
        match request {
            Request::SetImageDescription {
                image_description,
                render_intent,
            } => {
                let Some(surface) = surface else {
                    resource.post_error(Error::Inert, "wl_surface was destroyed");
                    return;
                };
                let Some(record) = image_description
                    .data::<DescriptionData>()
                    .and_then(DescriptionData::ready_record)
                    .cloned()
                else {
                    resource.post_error(Error::ImageDescription, "image description is not ready");
                    return;
                };
                if render_intent != WEnum::Value(RenderIntent::Perceptual) {
                    resource.post_error(
                        Error::RenderIntent,
                        "only the perceptual intent is supported",
                    );
                    return;
                }
                set_pending(&surface, Some(record));
            }
            Request::UnsetImageDescription => {
                let Some(surface) = surface else {
                    resource.post_error(Error::Inert, "wl_surface was destroyed");
                    return;
                };
                set_pending(&surface, None);
            }
            Request::Destroy => {
                let Some(surface) = surface else {
                    return;
                };
                with_states(&surface, |states| {
                    if let Some(attachment) = states.data_map.get::<Attachment>() {
                        attachment.0.store(false, Ordering::Release);
                    }
                    states.cached_state.get::<ColorCachedState>().pending().0 = None;
                });
            }
            _ => {}
        }
    }
}
