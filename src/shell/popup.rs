use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{
        PopupKind, find_popup_root_surface, get_popup_toplevel_coords,
        utils::bbox_from_surface_tree,
    },
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle},
    wayland::{
        compositor::with_states,
        shell::xdg::{PopupSurface, PositionerState, SurfaceCachedState},
    },
};
use tracing::{debug, info, trace, warn};

use crate::layout::LayoutRect;

use super::ShellState;

pub(super) struct Popup {
    pub(super) surface: PopupSurface,
    pub(super) positioner: PositionerState,
    pub(super) geometry: Rectangle<i32, Logical>,
    pub(super) mapped: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PopupConstraint {
    pub(crate) bounds: LayoutRect,
    pub(crate) parent_location: Point<i32, Logical>,
}

impl Popup {
    fn new(
        surface: PopupSurface,
        positioner: PositionerState,
        geometry: Rectangle<i32, Logical>,
    ) -> Self {
        Self {
            surface,
            positioner,
            geometry,
            mapped: false,
        }
    }
}

impl ShellState {
    pub(crate) fn add_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        let geometry = self.popup_geometry(&surface, positioner);
        apply_pending_state(&surface, positioner, geometry);

        info!(
            surface = ?surface.wl_surface().id(),
            parent = ?surface.get_parent_surface().map(|parent| parent.id()),
            ?geometry,
            "created XDG popup"
        );
        self.popups.push(Popup::new(surface, positioner, geometry));
    }

    pub(crate) fn reposition_popup(
        &mut self,
        surface: &PopupSurface,
        positioner: PositionerState,
        token: u32,
        constraint: Option<PopupConstraint>,
    ) {
        let geometry = constraint
            .map(|constraint| constrained_geometry(positioner, constraint))
            .unwrap_or_else(|| self.popup_geometry(surface, positioner));
        let Some(popup) = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface.wl_surface() == surface.wl_surface())
        else {
            warn!(
                surface = ?surface.wl_surface().id(),
                "ignored reposition for unknown XDG popup"
            );
            return;
        };

        popup.positioner = positioner;
        popup.geometry = geometry;
        apply_pending_state(&popup.surface, positioner, geometry);
        let serial = popup.surface.send_repositioned(token);
        trace!(
            surface = ?popup.surface.wl_surface().id(),
            ?serial,
            token,
            ?geometry,
            "sent XDG popup reposition configure"
        );
    }

    pub(super) fn handle_popup_commit(&mut self, surface: &WlSurface) -> Option<bool> {
        let popup = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface.wl_surface() == surface)?;

        if !popup.surface.is_initial_configure_sent() {
            match popup.surface.send_configure() {
                Ok(serial) => {
                    trace!(
                        surface = ?popup.surface.wl_surface().id(),
                        ?serial,
                        "sent initial XDG popup configure"
                    );
                }
                Err(error) => {
                    warn!(
                        surface = ?popup.surface.wl_surface().id(),
                        %error,
                        "failed to send initial XDG popup configure"
                    );
                    return None;
                }
            }
        }

        let mapped =
            with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false);
        if mapped == popup.mapped {
            trace!(surface = ?surface.id(), mapped, "committed XDG popup");
            return None;
        }

        popup.mapped = mapped;
        debug!(
            surface = ?surface.id(),
            mapped,
            geometry = ?popup.geometry,
            "changed XDG popup map state"
        );
        Some(mapped)
    }

    pub(super) fn reconfigure_popups_for_output(&mut self) {
        let updates = self
            .popups
            .iter()
            .enumerate()
            .filter_map(|(index, popup)| {
                let geometry = self.constrained_popup_geometry(&popup.surface, popup.positioner)?;
                (geometry != popup.geometry).then_some((index, geometry))
            })
            .collect::<Vec<_>>();

        for (index, geometry) in updates {
            let popup = &mut self.popups[index];
            popup.geometry = geometry;
            apply_pending_state(&popup.surface, popup.positioner, geometry);
            if popup.surface.is_initial_configure_sent() {
                match popup.surface.send_pending_configure() {
                    Ok(serial) => trace!(
                        surface = ?popup.surface.wl_surface().id(),
                        ?serial,
                        ?geometry,
                        "reconfigured constrained XDG popup"
                    ),
                    Err(error) => warn!(
                        surface = ?popup.surface.wl_surface().id(),
                        %error,
                        "failed to reconfigure constrained XDG popup"
                    ),
                }
            }
        }
    }

    pub(crate) fn apply_popup_constraint(
        &mut self,
        surface: &PopupSurface,
        constraint: PopupConstraint,
    ) -> bool {
        let Some(popup) = self
            .popups
            .iter_mut()
            .find(|popup| popup.surface.wl_surface() == surface.wl_surface())
        else {
            return false;
        };
        let geometry = constrained_geometry(popup.positioner, constraint);
        if popup.geometry == geometry {
            return false;
        }
        popup.geometry = geometry;
        apply_pending_state(&popup.surface, popup.positioner, geometry);
        if popup.surface.is_initial_configure_sent() {
            match popup.surface.send_pending_configure() {
                Ok(serial) => trace!(
                    surface = ?popup.surface.wl_surface().id(),
                    ?serial,
                    ?geometry,
                    "reconfigured layer-shell popup"
                ),
                Err(error) => warn!(
                    surface = ?popup.surface.wl_surface().id(),
                    %error,
                    "failed to reconfigure layer-shell popup"
                ),
            }
        }
        true
    }

    pub(super) fn popup_is_mapped(&self, surface: &WlSurface) -> bool {
        self.popups
            .iter()
            .any(|popup| popup.mapped && popup.surface.wl_surface() == surface)
    }

    fn popup_geometry(
        &self,
        surface: &PopupSurface,
        positioner: PositionerState,
    ) -> Rectangle<i32, Logical> {
        self.constrained_popup_geometry(surface, positioner)
            .unwrap_or_else(|| positioner.get_geometry())
    }

    fn constrained_popup_geometry(
        &self,
        surface: &PopupSurface,
        positioner: PositionerState,
    ) -> Option<Rectangle<i32, Logical>> {
        let popup = PopupKind::Xdg(surface.clone());
        let root = find_popup_root_surface(&popup).ok()?;
        let view = self
            .views
            .iter()
            .find(|view| view.root_surface() == &root)?;
        let output_bounds = self.desktop.bounds_for_view(view.id())?;
        let (_, target) = self.presented_target(view.id())?;
        let parent_location = Point::from(target.location) + get_popup_toplevel_coords(&popup);

        Some(constrained_geometry(
            positioner,
            PopupConstraint {
                bounds: output_bounds,
                parent_location,
            },
        ))
    }

    pub(super) fn popup_root_view(&self, surface: &WlSurface) -> Option<crate::desktop::ViewId> {
        let popup = self
            .popups
            .iter()
            .find(|popup| popup.surface.wl_surface() == surface)?;
        let root = find_popup_root_surface(&PopupKind::Xdg(popup.surface.clone())).ok()?;
        self.views
            .iter()
            .find(|view| view.root_surface() == &root)
            .map(|view| view.id())
    }
}

/// Resolves committed popup geometry against its drawable surface tree.
pub(super) fn effective_geometry(popup: &PopupKind) -> Rectangle<i32, Logical> {
    let PopupKind::Xdg(_) = popup else {
        return popup.geometry();
    };
    let bounds = bbox_from_surface_tree(popup.wl_surface(), (0, 0));
    // XDG geometry defaults to the surface tree and is clamped to its bounds
    with_states(popup.wl_surface(), |states| {
        states
            .cached_state
            .get::<SurfaceCachedState>()
            .current()
            .geometry
            .and_then(|geometry| geometry.intersection(bounds))
            .unwrap_or(bounds)
    })
}

fn constrained_geometry(
    positioner: PositionerState,
    constraint: PopupConstraint,
) -> Rectangle<i32, Logical> {
    let mut target = Rectangle::new(
        constraint.bounds.location.into(),
        constraint.bounds.size.into(),
    );
    target.loc -= constraint.parent_location;
    positioner.get_unconstrained_geometry(target)
}

fn apply_pending_state(
    surface: &PopupSurface,
    positioner: PositionerState,
    geometry: Rectangle<i32, Logical>,
) {
    surface.with_pending_state(|state| {
        state.positioner = positioner;
        state.geometry = geometry;
    });
}

#[cfg(test)]
mod tests {
    use smithay::{
        reexports::wayland_protocols::xdg::shell::server::xdg_positioner, utils::Rectangle,
    };

    use super::{PopupConstraint, PositionerState, constrained_geometry};

    #[test]
    fn nested_popup_slides_inside_its_output() {
        let positioner = PositionerState {
            rect_size: (100, 40).into(),
            anchor_rect: Rectangle::new((580, 10).into(), (10, 20).into()),
            anchor_edges: xdg_positioner::Anchor::Right,
            gravity: xdg_positioner::Gravity::Right,
            constraint_adjustment: xdg_positioner::ConstraintAdjustment::SlideX,
            ..PositionerState::default()
        };

        let geometry = constrained_geometry(
            positioner,
            PopupConstraint {
                bounds: crate::layout::LayoutRect::new((0, 0), (800, 600)),
                parent_location: (200, 0).into(),
            },
        );

        assert_eq!(geometry, Rectangle::new((500, 0).into(), (100, 40).into()));
    }
}
