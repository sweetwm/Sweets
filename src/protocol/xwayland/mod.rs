use std::time::Instant;

use smithay::{
    reexports::wayland_server::{Client, Resource, protocol::wl_surface::WlSurface},
    utils::{IsAlive, Logical, Point, Rectangle, Size},
    wayland::{
        xwayland_keyboard_grab::{XWaylandKeyboardGrab, XWaylandKeyboardGrabHandler},
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm,
        xwm::{Reorder, ResizeEdge, WmWindowProperty, X11Window, XwmId},
    },
};
use tracing::debug;

use crate::{
    desktop::RevealIntent,
    shell::{MappedToplevel, SurfaceTransition, X11OpeningActivation},
};

use super::{State, desktop::activation::ActivationOutcome};

mod output;

impl State {
    fn x11_client_state_request_allowed(
        &self,
        window: u32,
        request: crate::shell::ClientStateRequest,
        requested: bool,
    ) -> bool {
        let allowed = self.shell.x11_client_state_request_allowed(window, request);
        if !allowed {
            debug!(
                window,
                request = request.as_str(),
                requested,
                "refused X11 client state request by window rule"
            );
        }
        allowed
    }

    pub(crate) fn replace_xwayland_client(
        &mut self,
        client: Option<smithay::reexports::wayland_server::Client>,
    ) {
        self.xwayland_client = client;
    }

    pub(crate) fn install_xwm(&mut self, xwm: X11Wm) {
        self.xwm = Some(xwm);
        self.sync_x11_settings();
        self.sync_x11_output_policy();
        self.replay_wayland_selections_to_xwm();
        self.cursor_theme.request_x11_default(self.x11_client_scale);
        self.sync_x11_root_cursor();
    }

    pub(crate) fn sync_x11_root_cursor(&mut self) {
        let Some(frame) = self.cursor_theme.x11_default_frame(self.x11_client_scale) else {
            return;
        };
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        let size = Size::<u16, Logical>::from(frame.x11_size);
        let hotspot = Point::<u16, Logical>::from(frame.x11_hotspot);
        if let Err(error) = xwm.set_cursor(&frame.x11_rgba, size, hotspot) {
            tracing::debug!(%error, "failed to update the X11 root cursor");
        }
    }

    pub(crate) fn stop_xwm(&mut self) {
        if let Some(xwm) = self.xwm.as_ref().map(X11Wm::id) {
            self.clear_x11_selections(xwm);
        }
        self.xwm = None;
        self.remove_all_x11_windows();
    }

    pub(crate) fn x11_window_counts(&self) -> (usize, usize, usize) {
        self.shell.x11_window_counts()
    }

    pub(crate) fn xwayland_shell_state_mut(&mut self) -> &mut XWaylandShellState {
        self.xwayland_shell.as_mut().unwrap_or_else(|| {
            unreachable!("the private XWayland shell global exists whenever an XWM can run")
        })
    }

    pub(crate) fn xwm_mut(&mut self, id: XwmId) -> &mut X11Wm {
        self.xwm
            .as_mut()
            .filter(|xwm| xwm.id() == id)
            .unwrap_or_else(|| {
                unreachable!("Smithay dispatched an event for the installed XWM source")
            })
    }

    pub(crate) fn xwm_id(&self) -> Option<XwmId> {
        self.xwm.as_ref().map(X11Wm::id)
    }

    pub(crate) fn xwm_for_selection_transfer(&mut self, id: XwmId) -> Option<&mut X11Wm> {
        self.xwm.as_mut().filter(|xwm| xwm.id() == id)
    }

    pub(crate) fn x11_new_window(&mut self, surface: X11Surface) {
        self.shell.add_x11_window(surface);
    }

    pub(crate) fn x11_new_override_redirect(&mut self, surface: X11Surface) {
        self.shell.add_x11_override_redirect_window(surface);
    }

    pub(crate) fn x11_map_window(&mut self, surface: X11Surface) {
        let root = self.shell.map_x11_window(surface, self.opening_pointer());
        self.retry_legacy_x11_associations();
        if let Some(root) = root {
            self.finish_x11_surface_change(&root, true);
        }
    }

    pub(crate) fn x11_map_override_redirect(&mut self, surface: X11Surface) {
        let root = self.shell.map_unmanaged_x11(surface);
        self.retry_legacy_x11_associations();
        if let Some(root) = root {
            self.finish_x11_surface_change(&root, false);
        } else {
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn x11_associate_surface(&mut self, surface: X11Surface, root: WlSurface) {
        if self
            .shell
            .associate_x11_surface(surface.clone(), root.clone())
            .is_some()
        {
            self.finish_x11_surface_change(&root, true);
        }
        debug!(window = surface.window_id(), surface = ?root.id(), "associated X11 and Wayland surfaces");
    }

    pub(crate) fn retry_legacy_x11_associations(&mut self) {
        let Some(client) = self.xwayland_client.clone() else {
            return;
        };
        for (surface, surface_id) in self.shell.pending_legacy_x11(Instant::now()) {
            match client.object_from_protocol_id::<WlSurface>(&self.display_handle, surface_id) {
                Ok(root) => self.x11_associate_surface(surface, root),
                Err(error) => debug!(
                    ?error,
                    window = surface.window_id(),
                    surface = surface_id,
                    "legacy X11 surface id is not resolvable yet"
                ),
            }
        }
    }

    pub(crate) fn associate_legacy_x11_commit(&mut self, root: &WlSurface) {
        let Some(surface_id) = legacy_commit_surface_id(self.xwayland_client.as_ref(), root) else {
            return;
        };
        for surface in self
            .shell
            .pending_legacy_x11_for_commit(surface_id, Instant::now())
        {
            self.x11_associate_surface(surface, root.clone());
        }
    }

    pub(crate) fn x11_remove_window(&mut self, window: u32) {
        let close_pointer = self
            .shell
            .x11_surface_root(window)
            .and_then(|root| self.close_focus_pointer(&root));
        if let Some(root) = self.shell.remove_x11_window(window, close_pointer) {
            self.finish_removed_x11_surface(&root);
        }
    }

    pub(crate) fn x11_unmap_window(&mut self, surface: X11Surface) {
        let id = crate::shell::X11WindowId::new(surface.window_id());
        let root = if self.shell.has_unmanaged_x11(id) {
            self.shell.unmap_unmanaged_x11(id)
        } else {
            let close_pointer = self
                .shell
                .x11_surface_root(surface.window_id())
                .and_then(|root| self.close_focus_pointer(&root));
            self.shell
                .remove_x11_window(surface.window_id(), close_pointer)
        };
        if let Some(root) = root {
            self.finish_removed_x11_surface(&root);
        } else {
            self.repair_keyboard_focus();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn x11_focus_window(&mut self, window: u32) {
        if self.is_session_locked() || self.input_method_is_suspended() {
            return;
        }
        let change = self
            .shell
            .focus_unmanaged_x11(crate::shell::X11WindowId::new(window));
        if self
            .shell
            .unmanaged_x11_root(crate::shell::X11WindowId::new(window))
            .is_some()
        {
            self.apply_keyboard_focus(change);
            self.repair_pointer();
            self.redraw_requested = true;
            return;
        }
        let Some(root) = self.shell.x11_surface_root(window) else {
            return;
        };
        // an accepted activation is explicit, so it scrolls the window into view
        let change = self
            .shell
            .focus_toplevel_revealing(&root, Some(RevealIntent::Policy));
        self.apply_keyboard_focus(change);
        self.sync_foreign_toplevel_protocol();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn x11_active_window_request(
        &mut self,
        window: u32,
        timestamp: u32,
        currently_active: Option<u32>,
    ) {
        if self.is_session_locked() || self.input_method_is_suspended() {
            if self.shell.set_x11_attention(window, true) {
                self.sync_workspace_protocol();
                self.redraw_requested = true;
            }
            return;
        }
        let already_focused = self.shell.focused_x11_window() == Some(window);
        let startup_id = self.shell.x11_startup_id(window);
        // always consume the token, whatever a rule then decides, so `ignore`
        // cannot leak the bounded activation pool
        let token_authorized = self.consume_x11_startup_activation(startup_id);
        let same_client_handoff = currently_active
            .filter(|current| self.shell.focused_x11_window() == Some(*current))
            .and_then(|current| self.shell.x11_pid(current))
            .zip(self.shell.x11_pid(window))
            .is_some_and(|(current, requested)| current == requested);
        let authorized = already_focused || token_authorized || same_client_handoff;
        let rule = self.shell.x11_activation_policy(window);
        let outcome = ActivationOutcome::resolve(rule, authorized);
        if outcome.overrode(authorized) {
            tracing::debug!(
                window,
                rule = rule.map(sweets_config::OnActivate::as_str),
                authorized,
                "window rule overrode the X11 activation outcome"
            );
        }
        match outcome {
            ActivationOutcome::Ignore => {}
            ActivationOutcome::Focus => {
                if !self
                    .shell
                    .defer_x11_activation(window, X11OpeningActivation::Focus)
                {
                    self.x11_focus_window(window);
                }
            }
            ActivationOutcome::Urgency => {
                if self
                    .shell
                    .defer_x11_activation(window, X11OpeningActivation::Urgency)
                {
                    return;
                }
                let changed = self.shell.set_x11_attention(window, true);
                self.redraw_requested |= changed;
                if changed {
                    self.sync_workspace_protocol();
                }
                tracing::debug!(
                    window,
                    timestamp,
                    ?currently_active,
                    "converted unauthorized X11 activation request to urgency"
                );
            }
        }
    }

    pub(crate) fn set_x11_window_icon(
        &mut self,
        window: u32,
        icon: Option<crate::shell::ViewIcon>,
    ) {
        self.shell.set_x11_icon(window, icon);
    }

    pub(crate) fn x11_property_changed(&mut self, window: u32, property: WmWindowProperty) {
        if matches!(property, WmWindowProperty::Other(_)) {
            return;
        }
        tracing::trace!(window, ?property, "updated X11 property");
        self.shell.refresh_x11_properties(window, property);
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn x11_configure_request(
        &mut self,
        surface: &X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        reorder: Option<Reorder>,
    ) {
        self.shell
            .configure_x11_request(surface, x, y, width, height, reorder);
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(crate) fn x11_configure_notify(
        &mut self,
        surface: X11Surface,
        geometry: Rectangle<i32, Logical>,
        above: Option<X11Window>,
    ) {
        if self.shell.notify_x11_configure(surface, geometry, above) {
            self.sync_surface_output_membership();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    pub(crate) fn x11_move_request(&mut self, window: u32, button: u32) {
        let Some(root) = self.shell.x11_surface_root(window) else {
            return;
        };
        self.try_x11_client_window_grab(&root, button, crate::desktop::GrabKind::Move);
    }

    pub(crate) fn x11_resize_request(&mut self, window: u32, button: u32, edge: ResizeEdge) {
        let Some(root) = self.shell.x11_surface_root(window) else {
            return;
        };
        self.try_x11_client_window_grab(
            &root,
            button,
            crate::desktop::GrabKind::Resize(super::input::grab::resize_edge_from_x11(edge)),
        );
    }

    pub(crate) fn x11_set_fullscreen(&mut self, window: u32, fullscreen: bool) {
        if !self.x11_client_state_request_allowed(
            window,
            crate::shell::ClientStateRequest::Fullscreen,
            fullscreen,
        ) {
            return;
        }
        if let Some(root) = self.shell.x11_surface_root(window) {
            self.set_toplevel_fullscreen(&root, None, fullscreen, true);
        } else {
            self.shell
                .set_pending_x11_state(window, |state| state.fullscreen = Some(fullscreen));
        }
    }

    pub(crate) fn x11_set_maximized(&mut self, window: u32, maximized: bool) {
        if !self.x11_client_state_request_allowed(
            window,
            crate::shell::ClientStateRequest::Maximize,
            maximized,
        ) {
            return;
        }
        if let Some(root) = self.shell.x11_surface_root(window) {
            self.set_toplevel_maximized(&root, maximized, true);
        } else {
            self.shell
                .set_pending_x11_state(window, |state| state.maximized = Some(maximized));
        }
    }

    pub(crate) fn x11_set_minimized(&mut self, window: u32, minimized: bool) {
        if !self.x11_client_state_request_allowed(
            window,
            crate::shell::ClientStateRequest::Minimize,
            minimized,
        ) {
            return;
        }
        if let Some(root) = self.shell.x11_surface_root(window) {
            self.set_toplevel_minimized(&root, minimized);
        } else {
            self.shell
                .set_pending_x11_state(window, |state| state.minimized = Some(minimized));
        }
    }

    pub(crate) fn x11_set_stacking(
        &mut self,
        window: u32,
        stacking: crate::desktop::StackingClass,
    ) {
        if !self.x11_client_state_request_allowed(
            window,
            crate::shell::ClientStateRequest::Stacking,
            stacking != crate::desktop::StackingClass::Normal,
        ) {
            return;
        }
        if !self.shell.set_x11_stacking(window, stacking) {
            self.shell
                .set_pending_x11_state(window, |state| state.stacking = Some(stacking));
        }
        self.redraw_requested = true;
    }

    pub(crate) fn x11_set_attention(&mut self, window: u32, urgent: bool) {
        let changed = self.shell.set_x11_attention(window, urgent);
        if !changed {
            self.shell
                .set_pending_x11_state(window, |state| state.urgent = Some(urgent));
        }
        self.redraw_requested |= changed;
        if changed {
            self.sync_workspace_protocol();
        }
    }

    pub(crate) fn x11_disconnected(&mut self) {
        if let Some(xwm) = self.xwm.as_ref().map(X11Wm::id) {
            self.clear_x11_selections(xwm);
        }
        self.xwm = None;
        self.remove_all_x11_windows();
        self.invalidate_capture_and_scene_resources();
    }

    pub(crate) fn x11_runtime_failed(
        &mut self,
        client: &smithay::reexports::wayland_server::Client,
    ) {
        self.cancel_x11_keyboard_grab();
        self.cancel_x11_dnd_interaction();
        self.cancel_x11_client_pointer_interactions(client);
        self.x11_disconnected();
    }

    fn remove_all_x11_windows(&mut self) {
        let roots = self.shell.clear_x11_windows();
        for root in roots {
            self.finish_removed_x11_surface(&root);
        }
    }

    fn finish_x11_surface_change(&mut self, root: &WlSurface, commit_existing: bool) {
        let transition = if commit_existing {
            self.shell.handle_commit(
                root,
                self.opening_pointer(),
                !self.is_session_locked() && !self.input_method_is_suspended(),
            )
        } else {
            SurfaceTransition::None
        };
        let mut mapped_toplevel = None;
        if let SurfaceTransition::Mapped(mapped) = transition {
            if !self.input_method_is_suspended() {
                self.apply_mapped_toplevel_focus(&mapped);
            }
            mapped_toplevel = Some(mapped);
        }
        self.repair_keyboard_focus();
        if let Some(mapped) = mapped_toplevel.as_ref() {
            self.consider_follow_new_window(mapped);
        }
        self.sync_surface_output_membership();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.repair_pointer();
        self.redraw_requested = true;
    }

    pub(in crate::protocol) fn apply_mapped_toplevel_focus(&mut self, mapped: &MappedToplevel) {
        if self.is_session_locked()
            || (mapped.x11_activation.is_some() && self.input_method_is_suspended())
        {
            return;
        }
        let change = match mapped.x11_activation {
            Some(X11OpeningActivation::Focus) => self
                .shell
                .focus_toplevel_revealing(&mapped.surface, Some(RevealIntent::Policy)),
            Some(X11OpeningActivation::Urgency) => {
                self.shell.mark_toplevel_urgent(&mapped.surface);
                self.shell.focus_mapped_toplevel(mapped)
            }
            None => self.shell.focus_mapped_toplevel(mapped),
        };
        self.apply_keyboard_focus(change);
    }

    fn finish_removed_x11_surface(&mut self, root: &WlSurface) {
        self.cancel_window_grab_for_surface(root);
        self.dismiss_popups_for_root(root);
        self.leave_surface_outputs(root);
        self.repair_keyboard_focus();
        self.sync_surface_output_membership();
        self.sync_workspace_protocol();
        self.sync_foreign_toplevel_protocol();
        self.repair_pointer();
        self.redraw_requested = true;
    }
}

fn legacy_commit_surface_id(xwayland_client: Option<&Client>, surface: &WlSurface) -> Option<u32> {
    let client = xwayland_client?;
    // Wayland object numbers are local to the client that owns the surface.
    (surface.client().as_ref() == Some(client)).then(|| surface.id().protocol_id())
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        self.xwayland_shell_state_mut()
    }

    fn surface_associated(&mut self, _xwm: XwmId, root: WlSurface, surface: X11Surface) {
        self.x11_associate_surface(surface, root);
    }
}

impl XWaylandKeyboardGrabHandler for State {
    fn grab(
        &mut self,
        surface: WlSurface,
        seat: smithay::input::Seat<Self>,
        grab: XWaylandKeyboardGrab<Self>,
    ) {
        if self.keyboard_focus_for_xsurface(&surface).is_none() {
            debug!(surface = ?surface.id(), "denied ineligible X11 keyboard grab");
            return;
        }
        let Some(keyboard) = seat.get_keyboard() else {
            return;
        };
        if keyboard.is_grabbed() {
            debug!(surface = ?surface.id(), "denied X11 keyboard grab while another grab is active");
            return;
        }
        self.active_x11_keyboard_grab = Some(surface.clone());
        keyboard.set_grab(self, grab, smithay::utils::SERIAL_COUNTER.next_serial());
        debug!(surface = ?surface.id(), "accepted focused X11 keyboard grab");
    }

    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<Self::KeyboardFocus> {
        if self.is_session_locked()
            || self.input_method_is_suspended()
            || self.keyboard.is_grabbed()
            || !self.shell.is_focused_toplevel(surface)
        {
            return None;
        }
        self.keyboard.current_focus().filter(|focus| {
            focus.alive()
                && self.shell.keyboard_focus_target().as_ref() == Some(focus)
                && focus.xwm_id().is_some()
                && focus.wl_surface_owned().as_ref() == Some(surface)
        })
    }
}

impl State {
    pub(crate) fn repair_x11_keyboard_grab(&mut self) {
        let Some(surface) = self.active_x11_keyboard_grab.clone() else {
            return;
        };
        let live_protocol_grab = self
            .keyboard
            .with_grab(|_, grab| {
                grab.downcast_ref::<XWaylandKeyboardGrab<Self>>()
                    .is_some_and(|grab| grab.grab().is_alive())
            })
            .unwrap_or(false);
        let selected_output = self.shell.selected_output_name();
        let fullscreen = selected_output
            .is_some_and(|selected| self.shell.fullscreen_output_names().contains(&selected));
        let layer_owns_focus = self
            .layers
            .keyboard_focus(selected_output, fullscreen)
            .is_some();
        let valid = live_protocol_grab
            && !self.is_session_locked()
            && !self.input_method_is_suspended()
            && !layer_owns_focus
            && self.shell.is_focused_toplevel(&surface);
        if valid {
            return;
        }
        self.cancel_x11_keyboard_grab();
        self.repair_keyboard_focus();
    }

    pub(crate) fn cancel_x11_keyboard_grab(&mut self) {
        if self.active_x11_keyboard_grab.take().is_none() {
            return;
        }
        let keyboard = self.keyboard.clone();
        let is_x11_grab = keyboard
            .with_grab(|_, grab| grab.downcast_ref::<XWaylandKeyboardGrab<Self>>().is_some())
            .unwrap_or(false);
        if is_x11_grab {
            keyboard.unset_grab(self);
        }
        debug!("cancelled X11 keyboard grab");
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixStream, sync::Arc};

    use smithay::reexports::wayland_server::{
        Client, DataInit, Dispatch, Display, DisplayHandle, Resource,
        protocol::wl_surface::{self, WlSurface},
    };

    use super::legacy_commit_surface_id;

    struct TestDisplay;

    impl Dispatch<WlSurface, ()> for TestDisplay {
        fn request(
            _: &mut Self,
            _: &Client,
            _: &WlSurface,
            _: wl_surface::Request,
            _: &(),
            _: &DisplayHandle,
            _: &mut DataInit<'_, Self>,
        ) {
        }
    }

    #[test]
    fn legacy_commit_surface_id_requires_the_current_xwayland_client() {
        let display = Display::<TestDisplay>::new().expect("private Wayland display");
        let mut handle = display.handle();
        let (first_socket, _first_peer) = UnixStream::pair().expect("first socket pair");
        let (second_socket, _second_peer) = UnixStream::pair().expect("second socket pair");
        let first = handle
            .insert_client(first_socket, Arc::new(()))
            .expect("first client");
        let second = handle
            .insert_client(second_socket, Arc::new(()))
            .expect("second client");
        let surface = first
            .create_resource::<WlSurface, _, TestDisplay>(&handle, 1, ())
            .expect("first client's surface");
        let other = second
            .create_resource::<WlSurface, _, TestDisplay>(&handle, 1, ())
            .expect("second client's surface");
        let id = surface.id().protocol_id();

        assert_eq!(other.id().protocol_id(), id);
        assert_eq!(legacy_commit_surface_id(Some(&first), &surface), Some(id));
        assert_eq!(legacy_commit_surface_id(Some(&first), &other), None);
        assert_eq!(legacy_commit_surface_id(Some(&second), &surface), None);
        assert_eq!(legacy_commit_surface_id(Some(&second), &other), Some(id));
        assert_eq!(legacy_commit_surface_id(None, &surface), None);
    }
}
