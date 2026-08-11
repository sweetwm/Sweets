//! Ordinary-client-filtered protocol dispatch.
//!
//! The request flow follows the pinned Smithay implementation. Sweets keeps a
//! local dispatcher because that revision's stock global cannot apply the
//! ordinary-client visibility filter used by other privileged protocols.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    reexports::{
        wayland_protocols::ext::background_effect::v1::server::{
            ext_background_effect_manager_v1::{
                Error as ManagerError, ExtBackgroundEffectManagerV1, Request as ManagerRequest,
            },
            ext_background_effect_surface_v1::{
                Error as SurfaceError, ExtBackgroundEffectSurfaceV1, Request as SurfaceRequest,
            },
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, Weak,
            backend::{ClientId, GlobalId},
            protocol::wl_surface::WlSurface,
        },
    },
    wayland::{
        Dispatch2, GlobalDispatch2,
        background_effect::{BackgroundEffectSurfaceCachedState, ExtBackgroundEffectHandler},
        compositor::with_states,
    },
};

use super::super::super::{State, security};

#[derive(Debug)]
pub(crate) struct BackgroundEffectState {
    _global: GlobalId,
}

impl BackgroundEffectState {
    pub(crate) fn new(display: &DisplayHandle) -> Self {
        Self {
            _global: display.create_global::<State, ExtBackgroundEffectManagerV1, _>(
                1,
                BackgroundEffectGlobalData,
            ),
        }
    }
}

#[derive(Debug)]
struct BackgroundEffectGlobalData;

impl GlobalDispatch2<ExtBackgroundEffectManagerV1, State> for BackgroundEffectGlobalData {
    fn bind(
        &self,
        state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ExtBackgroundEffectManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, BackgroundEffectManagerData);
        manager.capabilities(state.capabilities());
    }

    fn can_view(&self, client: &Client) -> bool {
        security::client_is_unrestricted(client)
    }
}

#[derive(Debug)]
struct BackgroundEffectManagerData;

#[derive(Debug)]
struct EffectAttachment(AtomicBool);

impl Default for EffectAttachment {
    fn default() -> Self {
        Self(AtomicBool::new(false))
    }
}

impl Dispatch2<ExtBackgroundEffectManagerV1, State> for BackgroundEffectManagerData {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        manager: &ExtBackgroundEffectManagerV1,
        request: ManagerRequest,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        if let ManagerRequest::GetBackgroundEffect { id, surface } = request {
            let attached = with_states(&surface, |states| {
                states
                    .data_map
                    .get_or_insert_threadsafe(EffectAttachment::default)
                    .0
                    .swap(true, Ordering::AcqRel)
            });
            if attached {
                manager.post_error(
                    ManagerError::BackgroundEffectExists,
                    "wl_surface already has a background effect object",
                );
            } else {
                data_init.init(id, BackgroundEffectSurfaceData::new(surface));
            }
        }
    }
}

#[derive(Debug)]
struct BackgroundEffectSurfaceData(Mutex<Weak<WlSurface>>);

impl BackgroundEffectSurfaceData {
    fn new(surface: WlSurface) -> Self {
        Self(Mutex::new(surface.downgrade()))
    }

    fn surface(&self) -> Option<WlSurface> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
            .ok()
    }
}

impl Dispatch2<ExtBackgroundEffectSurfaceV1, State> for BackgroundEffectSurfaceData {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        effect: &ExtBackgroundEffectSurfaceV1,
        request: SurfaceRequest,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            SurfaceRequest::SetBlurRegion { region } => {
                let Some(surface) = self.surface() else {
                    effect.post_error(SurfaceError::SurfaceDestroyed, "wl_surface was destroyed");
                    return;
                };
                let region = region
                    .as_ref()
                    .map(smithay::wayland::compositor::get_region_attributes);
                with_states(&surface, |states| {
                    states
                        .cached_state
                        .get::<BackgroundEffectSurfaceCachedState>()
                        .pending()
                        .blur_region = region.clone();
                });
                if let Some(region) = region {
                    state.set_blur_region(surface, region);
                } else {
                    state.unset_blur_region(surface);
                }
            }
            SurfaceRequest::Destroy => {
                let Some(surface) = self.surface() else {
                    return;
                };
                with_states(&surface, |states| {
                    if let Some(attached) = states.data_map.get::<EffectAttachment>() {
                        attached.0.store(false, Ordering::Release);
                    }
                    states
                        .cached_state
                        .get::<BackgroundEffectSurfaceCachedState>()
                        .pending()
                        .blur_region = None;
                });
                state.unset_blur_region(surface);
            }
            _ => {}
        }
    }

    fn destroyed(
        &self,
        _state: &mut State,
        _client: ClientId,
        _resource: &ExtBackgroundEffectSurfaceV1,
    ) {
    }
}
