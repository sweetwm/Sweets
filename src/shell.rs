use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Size},
    wayland::shell::xdg::{PopupSurface, PositionerState, ToplevelSurface},
};
use tracing::{debug, info, trace, warn};

mod view;

use view::{View, ViewTransition};

#[derive(Default)]
pub(crate) struct ShellState {
    views: Vec<View>,
    popups: Vec<Popup>,
    output_size: Option<Size<i32, Logical>>,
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

    pub(crate) fn handle_commit(&mut self, surface: &WlSurface) -> SurfaceTransition {
        if let Some(index) = self.views.iter().position(|view| view.surface() == surface) {
            let transition = self.views[index].handle_commit(self.output_size);
            if transition == ViewTransition::Mapped && index + 1 != self.views.len() {
                let view = self.views.remove(index);
                self.views.push(view);
            }

            return match transition {
                ViewTransition::None => SurfaceTransition::None,
                ViewTransition::Mapped => SurfaceTransition::Mapped(surface.clone()),
                ViewTransition::Unmapped => SurfaceTransition::Unmapped(surface.clone()),
            };
        }

        if let Some(popup) = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface.wl_surface() == surface)
        {
            popup.handle_commit();
        }

        SurfaceTransition::None
    }

    pub(crate) fn remove_toplevel(&mut self, surface: &ToplevelSurface) -> Option<WlSurface> {
        let index = self
            .views
            .iter()
            .position(|view| view.surface() == surface.wl_surface())?;

        let view = self.views.remove(index);
        let wl_surface = view.surface().clone();
        info!(
            surface = ?wl_surface.id(),
            state = view.state_label(),
            "destroyed XDG toplevel"
        );
        Some(wl_surface)
    }

    pub(crate) fn remove_popup(&mut self, surface: &PopupSurface) -> bool {
        let Some(index) = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface.wl_surface())
        else {
            return false;
        };

        let popup = self.popups.remove(index);
        info!(
            surface = ?popup.surface.wl_surface().id(),
            mapped = popup.mapped,
            "destroyed XDG popup"
        );
        true
    }

    pub(crate) fn remove_surface(&mut self, surface: &WlSurface) -> bool {
        let mut removed = false;
        if let Some(index) = self.views.iter().position(|view| view.surface() == surface) {
            let view = self.views.remove(index);
            removed = true;
            debug!(
                surface = ?surface.id(),
                state = view.state_label(),
                "removed XDG toplevel after wl_surface destruction"
            );
        }

        if let Some(index) = self
            .popups
            .iter()
            .position(|popup| popup.surface.wl_surface() == surface)
        {
            let popup = self.popups.remove(index);
            removed = true;
            debug!(
                surface = ?surface.id(),
                mapped = popup.mapped,
                "removed XDG popup after wl_surface destruction"
            );
        }
        removed
    }

    pub(crate) fn prune_dead(&mut self) -> bool {
        let view_count = self.views.len();
        let popup_count = self.popups.len();
        self.views.retain(|view| {
            let retain = view.surface().is_alive();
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
        view_count != self.views.len() || popup_count != self.popups.len()
    }

    pub(crate) fn set_output_size(&mut self, size: Size<i32, Logical>) {
        if self.output_size == Some(size) {
            return;
        }

        self.output_size = Some(size);
        for view in &self.views {
            if let Some(serial) = view.update_output_size(size) {
                trace!(
                    surface = ?view.surface().id(),
                    ?serial,
                    ?size,
                    "configured XDG toplevel for nested output resize"
                );
            }
        }
    }

    pub(crate) fn render_surfaces(&self) -> impl Iterator<Item = &WlSurface> {
        self.views
            .iter()
            .rev()
            .filter(|view| view.is_mapped())
            .map(View::surface)
    }
}

pub(crate) enum SurfaceTransition {
    None,
    Mapped(WlSurface),
    Unmapped(WlSurface),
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
