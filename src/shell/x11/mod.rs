use std::time::Instant;

use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Rectangle},
    xwayland::X11Surface,
};
use tracing::{debug, info, warn};

use super::{ShellState, View, view::configure_x11_surface};

mod association;
mod coordinates;
mod focus;
pub(in crate::shell) mod properties;
mod relations;
mod unmanaged;
use association::LegacyAssociation;
pub(in crate::shell) use coordinates::X11CoordinateSpace;
pub(crate) use focus::X11FocusIntent;
use properties::{PendingX11State, X11Properties};
pub(super) use unmanaged::UnmanagedX11;
pub(crate) use unmanaged::X11WindowId;

#[derive(Clone, Copy, Debug)]
pub(crate) enum X11OpeningActivation {
    Focus,
    Urgency,
}

pub(super) struct PendingX11View {
    id: crate::desktop::ViewId,
    surface: X11Surface,
    root: Option<WlSurface>,
    map_requested: bool,
    legacy_association: LegacyAssociation,
    state_requests: PendingX11State,
    opening: Option<super::OpeningDecision>,
    activation: Option<X11OpeningActivation>,
    /// `_NET_WM_ICON` the compositor's X11 reader resolved before this window
    /// had a view to hold it
    icon: Option<super::ViewIcon>,
}

impl ShellState {
    pub(super) fn pending_x11_opening_policy(
        &self,
        window: u32,
    ) -> Option<&sweets_config::OpeningPolicy> {
        self.pending_x11
            .iter()
            .find(|pending| pending.surface.window_id() == window)
            .and_then(|pending| pending.opening.as_ref())
            .map(super::OpeningDecision::policy)
    }

    pub(crate) fn add_x11_window(&mut self, surface: X11Surface) {
        if surface.is_override_redirect() {
            self.add_x11_override_redirect_window(surface);
            return;
        }
        if self.has_x11_window(surface.window_id()) {
            return;
        }
        let root = self.remove_unmanaged_x11(X11WindowId::new(surface.window_id()));
        let Some(id) = self.desktop.create_view(false) else {
            warn!(
                window = surface.window_id(),
                "cannot allocate stable X11 view identifier"
            );
            return;
        };
        debug!(
            ?id,
            window = surface.window_id(),
            "recorded pending managed X11 window"
        );
        self.pending_x11.push(PendingX11View {
            id,
            surface,
            root,
            map_requested: false,
            legacy_association: LegacyAssociation::default(),
            state_requests: PendingX11State::default(),
            opening: None,
            activation: None,
            icon: None,
        });
    }

    pub(crate) fn add_x11_override_redirect_window(&mut self, surface: X11Surface) {
        let window = surface.window_id();
        let root = self.remove_managed_x11_representation(window);
        self.record_unmanaged_x11(surface.clone());
        if let Some(root) = root.or_else(|| surface.wl_surface()) {
            self.associate_unmanaged_x11(surface, root);
        }
    }

    pub(crate) fn defer_x11_activation(
        &mut self,
        window: u32,
        activation: X11OpeningActivation,
    ) -> bool {
        let Some(pending) = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == window && pending.map_requested)
        else {
            return false;
        };
        if matches!(activation, X11OpeningActivation::Focus) || pending.activation.is_none() {
            pending.activation = Some(activation);
        }
        debug!(
            window,
            ?activation,
            "deferred X11 activation until first map"
        );
        true
    }

    pub(crate) fn associate_x11_surface(
        &mut self,
        surface: X11Surface,
        root: WlSurface,
    ) -> Option<WlSurface> {
        if surface.is_override_redirect() {
            self.remove_managed_x11_representation(surface.window_id());
            return self.associate_unmanaged_x11(surface, root);
        }
        self.ensure_pending_x11(surface.clone());
        let pending = self
            .pending_x11
            .iter_mut()
            .find(|pending| pending.surface.window_id() == surface.window_id())?;
        pending.root = Some(root.clone());
        pending.legacy_association.attempts = 0;
        if pending.map_requested {
            self.publish_x11(surface.window_id())
        } else {
            None
        }
    }

    pub(crate) fn map_x11_window(
        &mut self,
        surface: X11Surface,
        pointer: Option<(f64, f64)>,
    ) -> Option<WlSurface> {
        self.ensure_pending_x11(surface.clone());
        let window = surface.window_id();
        let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        else {
            return surface.wl_surface();
        };
        let id = self.pending_x11[index].id;
        let properties =
            X11Properties::capture(&surface).with_requests(self.pending_x11[index].state_requests);
        debug!(
            window,
            input_model = ?surface.input_model(),
            window_type = ?surface.window_type(),
            focus_intent = ?properties.focus_intent,
            "resolved X11 map policy"
        );
        if self.pending_x11[index].opening.is_none() {
            self.desktop.set_borderless(id, properties.borderless);
            self.desktop.set_size_hints(id, properties.size_hints);
            self.desktop.set_stacking_class(id, properties.stacking);
            self.desktop
                .set_auto_focus_on_map(id, properties.focus_intent.accepts_automatic_focus());
            self.apply_x11_dialog_policy(id, &surface);
            if properties.floating {
                self.desktop
                    .set_initial_floating_size(id, properties.initial_size);
            }
            if properties.fullscreen {
                self.desktop.set_fullscreen(id, None, true);
            } else if properties.maximized {
                self.desktop.set_maximized(id, true);
            }
            self.desktop.set_minimized(id, properties.minimized);
            self.desktop.set_urgent_state(id, properties.urgent);
            let metadata = properties::X11Metadata::capture(&surface);
            let identity = sweets_config::ViewIdentity::xwayland(
                metadata.class,
                metadata.instance,
                metadata.title,
                metadata.window_type == Some(smithay::xwayland::xwm::WmWindowType::Dialog),
                surface.is_transient_for().is_some(),
            );
            let (mut decision, error) = self.opening_rules.resolve(identity);
            self.apply_opening_decision(id, &mut decision, error, pointer);
            self.desktop.set_rule_border_width(
                id,
                self.appearance_rules
                    .resolve(decision.identity())
                    .border_width(),
            );
            decision.group_target = self.resolve_tab_opening(id, &decision);
            self.desktop.stage_opening_group(id, decision.group_target);
            if decision.allows_cascade() {
                self.desktop.place_opening_floating(id);
            }
            self.pending_x11[index].opening = Some(decision);
        }
        let target = self.desktop.initial_content_target(id);
        if let Some(target) = target {
            let rectangle =
                Rectangle::<i32, Logical>::new(target.location.into(), target.size.into());
            if let Err(error) = configure_x11_surface(&surface, Some(target), self.x11_coordinates)
            {
                warn!(%error, window, ?rectangle, "denied X11 map because initial configure failed");
                return None;
            }
        }
        if let Err(error) = surface.set_mapped(true) {
            warn!(%error, window, "denied X11 map because reparented window could not be mapped");
            return None;
        }
        self.pending_x11[index].map_requested = true;
        self.pending_x11[index]
            .legacy_association
            .started
            .get_or_insert_with(Instant::now);
        self.publish_x11(window)
    }

    pub(crate) fn remove_x11_window(
        &mut self,
        window: u32,
        close_pointer: Option<smithay::utils::Point<f64, smithay::utils::Logical>>,
    ) -> Option<WlSurface> {
        if let Some(root) = self.remove_unmanaged_x11(X11WindowId::new(window)) {
            return Some(root);
        }
        if let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.surface.window_id() == window)
        {
            let pending = self.pending_x11.remove(index);
            self.desktop.remove_view(pending.id);
            return pending.root;
        }
        let index = self
            .views
            .iter()
            .position(|view| view.x11_window_id() == Some(window))?;
        let root = self.views[index].root_surface().clone();
        self.handle_close_destroy(&root, close_pointer);
        self.remember_closing_geometry(self.views[index].id());
        let view = self.views.remove(index);
        self.cancel_floating_resize(view.id());
        self.close_minimize_presentation(view.id());
        self.desktop.remove_view(view.id());
        self.forget_resize_view(view.id());
        self.sync_toplevel_configures();
        self.reconfigure_popups_if_transaction_idle();
        info!(view = ?view.id(), window, surface = ?root.id(), "removed managed X11 window");
        Some(root)
    }

    pub(crate) fn remove_pending_x11_surface(&mut self, root: &WlSurface) -> bool {
        if self.dissociate_unmanaged_x11(root) {
            return true;
        }
        let Some(index) = self
            .pending_x11
            .iter()
            .position(|pending| pending.root.as_ref() == Some(root))
        else {
            return false;
        };
        let pending = self.pending_x11.remove(index);
        self.desktop.remove_view(pending.id);
        true
    }

    pub(crate) fn clear_x11_windows(&mut self) -> Vec<WlSurface> {
        let windows = self
            .views
            .iter()
            .filter_map(View::x11_window_id)
            .collect::<Vec<_>>();
        let roots: Vec<WlSurface> = windows
            .into_iter()
            .filter_map(|window| self.remove_x11_window(window, None))
            .collect();
        let pending = std::mem::take(&mut self.pending_x11);
        for view in pending {
            self.desktop.remove_view(view.id);
        }
        let mut roots = roots;
        roots.extend(
            std::mem::take(&mut self.unmanaged_x11)
                .into_iter()
                .filter_map(|window| window.root),
        );
        self.unmanaged_focus.clear();
        roots
    }

    pub(crate) fn x11_window_counts(&self) -> (usize, usize, usize) {
        let managed = self
            .views
            .iter()
            .filter(|view| view.x11_window_id().is_some())
            .count();
        (managed, self.pending_x11.len(), self.unmanaged_x11.len())
    }

    pub(crate) fn x11_surface_root(&self, window: u32) -> Option<WlSurface> {
        self.views
            .iter()
            .find(|view| view.x11_window_id() == Some(window))
            .map(|view| view.root_surface().clone())
            .or_else(|| {
                self.pending_x11
                    .iter()
                    .find(|pending| pending.surface.window_id() == window)
                    .and_then(|pending| pending.root.clone())
            })
            .or_else(|| self.unmanaged_x11_root(X11WindowId::new(window)))
    }

    pub(crate) fn configure_x11_request(
        &mut self,
        surface: &X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        reorder: Option<smithay::xwayland::xwm::Reorder>,
    ) {
        if surface.is_override_redirect() {
            self.configure_unmanaged_x11_request(surface, x, y, width, height, reorder);
            return;
        }
        if let Some(id) = self
            .views
            .iter()
            .find(|view| view.x11_window_id() == Some(surface.window_id()))
            .map(View::id)
        {
            self.sync_toplevel_configure(id);
            return;
        }
        let current = self.x11_coordinates.to_sweets(surface.last_configure());
        let (requested_x, requested_y) = self.x11_coordinates.to_sweets_location(
            x.unwrap_or(
                current
                    .loc
                    .x
                    .saturating_add(self.x11_coordinates.offset().0),
            ),
            y.unwrap_or(
                current
                    .loc
                    .y
                    .saturating_add(self.x11_coordinates.offset().1),
            ),
        );
        let size = (
            width
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.w)
                .max(1),
            height
                .and_then(|value| i32::try_from(value).ok())
                .unwrap_or(current.size.h)
                .max(1),
        );
        let requested =
            Rectangle::<i32, Logical>::new((requested_x, requested_y).into(), size.into());
        let requested = crate::layout::LayoutRect::new(
            (requested.loc.x, requested.loc.y),
            (requested.size.w, requested.size.h),
        );
        if let Err(error) = configure_x11_surface(surface, Some(requested), self.x11_coordinates) {
            debug!(%error, window = surface.window_id(), "failed to acknowledge unmapped X11 configure request");
        }
    }

    pub(crate) fn notify_x11_configure(
        &mut self,
        surface: X11Surface,
        geometry: Rectangle<i32, Logical>,
        above: Option<u32>,
    ) -> bool {
        if !surface.is_override_redirect() {
            return false;
        }
        let above_is_managed = above.is_some_and(|window| {
            self.views
                .iter()
                .any(|view| view.x11_window_id() == Some(window))
                || self
                    .pending_x11
                    .iter()
                    .any(|pending| pending.surface.window_id() == window)
        });
        self.notify_unmanaged_x11_configure(
            surface,
            self.x11_coordinates.to_sweets(geometry),
            above,
            above_is_managed,
        )
    }
}
