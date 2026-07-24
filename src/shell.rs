use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::shell::xdg::{PopupSurface, PositionerState, ToplevelSurface},
};
use tracing::{debug, info, trace, warn};

#[derive(Default)]
pub(crate) struct ShellState {
    views: Vec<View>,
    popups: Vec<Popup>,
}

impl ShellState {
    pub(crate) fn add_toplevel(&mut self, surface: ToplevelSurface) {
        info!(
            surface = ?surface.wl_surface().id(),
            "created XDG toplevel"
        );
        self.views.push(View::new(surface));
    }

    pub(crate) fn add_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });

        info!(
            surface = ?surface.wl_surface().id(),
            parent = ?surface.get_parent_surface().map(|parent| parent.id()),
            "created XDG popup"
        );
        self.popups.push(Popup::new(surface));
    }

    pub(crate) fn reposition_popup(
        &mut self,
        surface: &PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let Some(popup) = self
            .popups
            .iter()
            .find(|popup| popup.surface.wl_surface() == surface.wl_surface())
        else {
            warn!(
                surface = ?surface.wl_surface().id(),
                "ignored reposition for unknown XDG popup"
            );
            return;
        };

        popup.surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        let serial = popup.surface.send_repositioned(token);
        trace!(
            surface = ?popup.surface.wl_surface().id(),
            ?serial,
            token,
            "sent XDG popup reposition configure"
        );
    }

    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) {
        if let Some(view) = self.views.iter_mut().find(|view| view.surface() == surface) {
            view.handle_commit();
            return;
        }

        if let Some(popup) = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface.wl_surface() == surface)
        {
            popup.handle_commit();
        }
    }

    pub(crate) fn remove_toplevel(&mut self, surface: &ToplevelSurface) {
        let Some(index) = self
            .views
            .iter()
            .position(|view| view.surface() == surface.wl_surface())
        else {
            return;
        };

        let view = self.views.remove(index);
        info!(
            surface = ?view.surface().id(),
            state = ?view.state,
            "destroyed XDG toplevel"
        );
    }

    pub(crate) fn remove_popup(&mut self, surface: &PopupSurface) {
        let Some(index) = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface.wl_surface())
        else {
            return;
        };

        let popup = self.popups.remove(index);
        info!(
            surface = ?popup.surface.wl_surface().id(),
            mapped = popup.mapped,
            "destroyed XDG popup"
        );
    }

    pub(crate) fn remove_surface(&mut self, surface: &WlSurface) {
        if let Some(index) = self.views.iter().position(|view| view.surface() == surface) {
            let view = self.views.remove(index);
            debug!(
                surface = ?surface.id(),
                state = ?view.state,
                "removed XDG toplevel after wl_surface destruction"
            );
        }

        if let Some(index) = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface)
        {
            let popup = self.popups.remove(index);
            debug!(
                surface = ?surface.id(),
                mapped = popup.mapped,
                "removed XDG popup after wl_surface destruction"
            );
        }
    }

    pub(crate) fn prune_dead(&mut self) {
        self.views.retain(|view| {
            let retain = view.surface.alive();
            if !retain {
                debug!(
                    surface = ?view.surface().id(),
                    "pruned disconnected XDG toplevel"
                );
            }
            retain
        });
        self.popups.retain(|popup| {
            let retain = popup.surface.alive();
            if !retain {
                debug!(
                    surface = ?popup.surface.wl_surface().id(),
                    "pruned disconnected XDG popup"
                );
            }
            retain
        });
    }
}

struct View {
    surface: ToplevelSurface,
    state: ViewState,
}

impl View {
    fn new(surface: ToplevelSurface) -> Self {
        Self {
            surface,
            state: ViewState::AwaitingInitialConfigure,
        }
    }

    fn surface(&self) -> &WlSurface {
        self.surface.wl_surface()
    }

    fn handle_commit(&mut self) {
        if !self.surface.is_initial_configure_sent() {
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
            }
            (ViewState::AwaitingInitialConfigure, true) | (ViewState::Unmapped, true) => {
                self.state = ViewState::Mapped;
                info!(surface = ?self.surface().id(), "mapped XDG toplevel");
            }
            (ViewState::Mapped, false) => {
                self.state = ViewState::Unmapped;
                info!(surface = ?self.surface().id(), "unmapped XDG toplevel");
            }
            (state, _) => {
                trace!(
                    surface = ?self.surface().id(),
                    ?state,
                    mapped,
                    "committed XDG toplevel"
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ViewState {
    AwaitingInitialConfigure,
    Unmapped,
    Mapped,
}

struct Popup {
    surface: PopupSurface,
    mapped: bool,
}

impl Popup {
    fn new(surface: PopupSurface) -> Self {
        Self {
            surface,
            mapped: false,
        }
    }

    fn handle_commit(&mut self) {
        if !self.surface.is_initial_configure_sent() {
            match self.surface.send_configure() {
                Ok(serial) => {
                    trace!(
                        surface = ?self.surface.wl_surface().id(),
                        ?serial,
                        "sent initial XDG popup configure"
                    );
                }
                Err(error) => {
                    warn!(
                        surface = ?self.surface.wl_surface().id(),
                        %error,
                        "failed to send initial XDG popup configure"
                    );
                    return;
                }
            }
        }

        let mapped = with_renderer_surface_state(self.surface.wl_surface(), |state| {
            state.buffer().is_some()
        })
        .unwrap_or(false);
        if mapped != self.mapped {
            self.mapped = mapped;
            debug!(
                surface = ?self.surface.wl_surface().id(),
                mapped,
                "changed XDG popup map state"
            );
        } else {
            trace!(
                surface = ?self.surface.wl_surface().id(),
                mapped,
                "committed XDG popup"
            );
        }
    }
}
