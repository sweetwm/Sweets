//! Surface-owned tearing hints are applied with the corresponding Wayland commit.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::{
    reexports::{
        wayland_protocols::wp::tearing_control::v1::server::{
            wp_tearing_control_manager_v1::{self as manager, WpTearingControlManagerV1},
            wp_tearing_control_v1::{self as control, WpTearingControlV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, WEnum, Weak,
            protocol::wl_surface::WlSurface,
        },
    },
    wayland::{
        Dispatch2, GlobalDispatch2,
        compositor::{Cacheable, SurfaceData, with_states},
    },
};

use super::State;

#[derive(Clone, Copy, Default)]
struct Hint(bool);

impl Cacheable for Hint {
    fn commit(&mut self, _display: &DisplayHandle) -> Self {
        *self
    }

    fn merge_into(self, current: &mut Self, _display: &DisplayHandle) {
        *current = self;
    }
}

pub(crate) fn committed_async(states: &SurfaceData) -> bool {
    states.cached_state.has::<Hint>() && states.cached_state.get::<Hint>().current().0
}

pub(super) fn observe_applied_commit(surface: &WlSurface) {
    const TARGET: &str = "diagnostics::sweets::tearing_hint";
    if tracing::enabled!(target: TARGET, tracing::Level::DEBUG) {
        with_states(surface, |states| {
            if states.cached_state.has::<Hint>() {
                tracing::debug!(target: TARGET, surface = ?surface.id(), hint_async = committed_async(states), "applied tearing hint");
            }
        });
    }
}

#[derive(Default)]
struct Attached(AtomicBool);

struct Manager;
struct Controller(Weak<WlSurface>);

pub(super) fn register(display: &DisplayHandle) {
    display.create_global::<State, WpTearingControlManagerV1, _>(1, Manager);
}

impl GlobalDispatch2<WpTearingControlManagerV1, State> for Manager {
    fn bind(
        &self,
        _state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<WpTearingControlManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        data_init.init(resource, Manager);
    }
}

impl Dispatch2<WpTearingControlManagerV1, State> for Manager {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        manager: &WpTearingControlManagerV1,
        request: manager::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        if let manager::Request::GetTearingControl { id, surface } = request {
            let duplicate = with_states(&surface, |states| {
                states.data_map.insert_if_missing(Attached::default);
                states
                    .data_map
                    .get::<Attached>()
                    .is_some_and(|attached| attached.0.swap(true, Ordering::Relaxed))
            });
            data_init.init(id, Controller(surface.downgrade()));
            if duplicate {
                tracing::debug!(surface = ?surface.id(), "refused duplicate tearing control");
                manager.post_error(
                    manager::Error::TearingControlExists,
                    "surface already has a tearing controller",
                );
            }
        }
    }
}

impl Dispatch2<WpTearingControlV1, State> for Controller {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        resource: &WpTearingControlV1,
        request: control::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        let Ok(surface) = self.0.upgrade() else {
            return;
        };
        match request {
            control::Request::SetPresentationHint { hint } => {
                let WEnum::Value(hint) = hint else {
                    tracing::debug!(?hint, "refused invalid tearing hint");
                    resource.post_error(1_u32, "invalid tearing presentation hint");
                    return;
                };
                with_states(&surface, |states| {
                    states.cached_state.get::<Hint>().pending().0 =
                        hint == control::PresentationHint::Async;
                });
            }
            control::Request::Destroy => {
                with_states(&surface, |states| {
                    if let Some(attached) = states.data_map.get::<Attached>() {
                        attached.0.store(false, Ordering::Relaxed);
                    }
                    *states.cached_state.get::<Hint>().pending() = Hint::default();
                });
            }
            _ => {}
        }
    }
}
