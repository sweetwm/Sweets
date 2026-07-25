use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Point, Size},
    wayland::{
        compositor::with_states,
        shell::xdg::{SurfaceCachedState, ToplevelSurface},
    },
};
use tracing::{info, trace};

pub(super) struct View {
    surface: ToplevelSurface,
    state: ViewState,
}

impl View {
    pub(super) fn new(surface: ToplevelSurface) -> Self {
        Self {
            surface,
            state: ViewState::AwaitingInitialConfigure,
        }
    }

    pub(super) fn surface(&self) -> &WlSurface {
        self.surface.wl_surface()
    }

    pub(super) fn state_label(&self) -> &'static str {
        match self.state {
            ViewState::AwaitingInitialConfigure => "awaiting-initial-configure",
            ViewState::Unmapped => "unmapped",
            ViewState::Mapped => "mapped",
        }
    }

    pub(super) fn is_mapped(&self) -> bool {
        self.state == ViewState::Mapped
    }

    pub(super) fn window_geometry_location(&self) -> Point<i32, Logical> {
        with_states(self.surface(), |states| {
            states
                .cached_state
                .get::<SurfaceCachedState>()
                .current()
                .geometry
                .map(|geometry| geometry.loc)
                .unwrap_or_default()
        })
    }

    pub(super) fn handle_commit(
        &mut self,
        output_size: Option<Size<i32, Logical>>,
    ) -> ViewTransition {
        if !self.surface.is_initial_configure_sent() {
            if let Some(size) = output_size {
                self.configure(size);
            }
            let serial = self.surface.send_configure();
            trace!(
                surface = ?self.surface().id(),
                ?serial,
                "sent initial XDG toplevel configure"
            );
        }

        let mapped = with_renderer_surface_state(self.surface(), |state| state.buffer().is_some())
            .unwrap_or(false);

        match (self.state, mapped) {
            (ViewState::AwaitingInitialConfigure, false) => {
                self.state = ViewState::Unmapped;
                trace!(
                    surface = ?self.surface().id(),
                    state = ?self.state,
                    mapped,
                    "committed XDG toplevel"
                );
                ViewTransition::None
            }
            (ViewState::AwaitingInitialConfigure, true) | (ViewState::Unmapped, true) => {
                self.state = ViewState::Mapped;
                info!(surface = ?self.surface().id(), "mapped XDG toplevel");
                ViewTransition::Mapped
            }
            (ViewState::Mapped, false) => {
                self.state = ViewState::Unmapped;
                info!(surface = ?self.surface().id(), "unmapped XDG toplevel");
                ViewTransition::Unmapped
            }
            (state, _) => {
                trace!(
                    surface = ?self.surface().id(),
                    ?state,
                    mapped,
                    "committed XDG toplevel"
                );
                ViewTransition::None
            }
        }
    }

    pub(super) fn configure(&self, size: Size<i32, Logical>) {
        self.surface.with_pending_state(|state| {
            state.size = Some(size);
            state.bounds = Some(size);
        });
    }

    pub(super) fn update_output_size(
        &self,
        size: Size<i32, Logical>,
    ) -> Option<smithay::utils::Serial> {
        self.configure(size);
        self.surface
            .is_initial_configure_sent()
            .then(|| self.surface.send_pending_configure())
            .flatten()
    }

    pub(super) fn set_activated(&self, active: bool) -> Option<smithay::utils::Serial> {
        let changed = self.surface.with_pending_state(|state| {
            if active {
                state.states.set(xdg_toplevel::State::Activated)
            } else {
                state.states.unset(xdg_toplevel::State::Activated)
            }
        });
        (changed && self.surface.is_initial_configure_sent())
            .then(|| self.surface.send_pending_configure())
            .flatten()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ViewState {
    AwaitingInitialConfigure,
    Unmapped,
    Mapped,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ViewTransition {
    None,
    Mapped,
    Unmapped,
}
