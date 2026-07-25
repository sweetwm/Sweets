use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Size},
    wayland::shell::xdg::{PopupSurface, PositionerState, ToplevelSurface},
};
use tracing::{debug, info, trace, warn};

mod hit_test;
mod popup;
mod view;

pub(crate) use hit_test::PointerTarget;
use popup::Popup;
use view::{View, ViewTransition};

#[derive(Default)]
pub(crate) struct ShellState {
    views: Vec<View>,
    popups: Vec<Popup>,
    output_size: Option<Size<i32, Logical>>,
    focused_surface: Option<WlSurface>,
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

    pub(crate) fn set_output_size(&mut self, size: Option<Size<i32, Logical>>) {
        if self.output_size == size {
            return;
        }

        self.output_size = size;
        let Some(size) = size else {
            return;
        };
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

    pub(crate) fn focus_toplevel(&mut self, surface: &WlSurface) -> Option<KeyboardFocusChange> {
        let index = self
            .views
            .iter()
            .position(|view| view.is_mapped() && view.surface() == surface)?;
        if index + 1 != self.views.len() {
            let view = self.views.remove(index);
            self.views.push(view);
        }
        self.set_keyboard_focus(Some(surface.clone()))
    }

    pub(crate) fn repair_keyboard_focus(&mut self) -> Option<KeyboardFocusChange> {
        if self.focused_surface.as_ref().is_some_and(|focused| {
            self.views
                .iter()
                .any(|view| view.is_mapped() && view.surface() == focused)
        }) {
            return None;
        }

        let next = self
            .views
            .iter()
            .rev()
            .find(|view| view.is_mapped())
            .map(|view| view.surface().clone());
        self.set_keyboard_focus(next)
    }

    fn set_keyboard_focus(&mut self, next: Option<WlSurface>) -> Option<KeyboardFocusChange> {
        if self.focused_surface == next {
            return None;
        }

        self.focused_surface.clone_from(&next);
        for view in &self.views {
            let active = next
                .as_ref()
                .is_some_and(|surface| view.surface() == surface);
            if let Some(serial) = view.set_activated(active) {
                trace!(
                    surface = ?view.surface().id(),
                    ?serial,
                    active,
                    "configured XDG toplevel activation"
                );
            }
        }

        match next {
            Some(surface) => {
                info!(surface = ?surface.id(), "focused XDG toplevel");
                Some(KeyboardFocusChange::Set(surface))
            }
            None => {
                info!("cleared XDG toplevel focus");
                Some(KeyboardFocusChange::Clear)
            }
        }
    }
}

pub(crate) enum SurfaceTransition {
    None,
    Mapped(WlSurface),
    Unmapped(WlSurface),
}

pub(crate) enum KeyboardFocusChange {
    Set(WlSurface),
    Clear,
}
