use smithay::{
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, find_popup_root_surface,
    },
    input::pointer::Focus,
    reexports::wayland_server::{
        Resource,
        protocol::{wl_seat, wl_surface::WlSurface},
    },
    utils::Serial,
    wayland::shell::xdg::{
        PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler,
        XdgShellState,
        dialog::{ToplevelDialogHint, XdgDialogHandler},
    },
};
use tracing::{debug, trace};

use super::State;

impl State {
    pub(in crate::protocol) fn dismiss_popups_for_root(&mut self, root: &WlSurface) {
        self.end_popup_grab_for_root(root);
        if self.layers.is_layer_root(root) {
            for (popup, _) in PopupManager::popups_for_surface(root) {
                self.leave_surface_tree_outputs(popup.wl_surface());
            }
        }
        loop {
            let Some((popup, _)) = PopupManager::popups_for_surface(root).last() else {
                break;
            };
            if PopupManager::dismiss_popup(root, &popup).is_err() {
                break;
            }
        }
    }

    fn client_state_request_allowed(
        &mut self,
        surface: &WlSurface,
        request: crate::shell::ClientStateRequest,
        requested: bool,
        acknowledge: bool,
    ) -> bool {
        if self.shell.client_state_request_allowed(surface, request) {
            return true;
        }
        debug!(
            surface = ?surface.id(),
            request = request.as_str(),
            requested,
            "refused XDG client state request by window rule"
        );
        if acknowledge {
            self.shell.acknowledge_toplevel_state_request(surface);
        }
        false
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.handle_client_pong(client);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.shell.add_toplevel(surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        if let Err(error) = self
            .popup_manager
            .track_popup(PopupKind::Xdg(surface.clone()))
        {
            debug!(
                surface = ?surface.wl_surface().id(),
                %error,
                "failed to track XDG popup"
            );
        }
        self.shell.add_popup(surface.clone(), positioner);
        if let Some(constraint) = self.layers.popup_constraint(&surface) {
            self.shell.apply_popup_constraint(&surface, constraint);
            self.sync_surface_output_membership();
        }
    }

    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let changed = self.shell.sync_toplevel_parent(surface.wl_surface());
        // The modal relationship can change even when dialog placement does not.
        self.redraw_requested = true;
        if changed {
            self.sync_surface_output_membership();
            self.sync_foreign_toplevel_protocol();
            self.repair_keyboard_focus();
            self.repair_pointer();
            self.redraw_requested = true;
        }
    }

    fn app_id_changed(&mut self, _surface: ToplevelSurface) {
        self.sync_foreign_toplevel_protocol();
    }

    fn title_changed(&mut self, _surface: ToplevelSurface) {
        self.sync_foreign_toplevel_protocol();
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        self.try_client_window_grab(surface.wl_surface(), serial, crate::desktop::GrabKind::Move);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: wl_seat::WlSeat,
        serial: Serial,
        edges: smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge,
    ) {
        let Some(edges) = super::window_grab::resize_edge_from_xdg(edges) else {
            debug!(
                surface = ?surface.wl_surface().id(),
                ?serial,
                "denied XDG resize request without valid edges"
            );
            return;
        };
        self.try_client_window_grab(
            surface.wl_surface(),
            serial,
            crate::desktop::GrabKind::Resize(edges),
        );
    }

    fn fullscreen_request(
        &mut self,
        surface: ToplevelSurface,
        output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
        if !self.client_state_request_allowed(
            surface.wl_surface(),
            crate::shell::ClientStateRequest::Fullscreen,
            true,
            true,
        ) {
            return;
        }
        let requested_output = output
            .as_ref()
            .and_then(|output| self.output_name_from_resource(output));
        self.set_toplevel_fullscreen(
            surface.wl_surface(),
            requested_output.as_deref(),
            true,
            true,
        );
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if !self.client_state_request_allowed(
            surface.wl_surface(),
            crate::shell::ClientStateRequest::Fullscreen,
            false,
            true,
        ) {
            return;
        }
        self.set_toplevel_fullscreen(surface.wl_surface(), None, false, true);
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if !self.client_state_request_allowed(
            surface.wl_surface(),
            crate::shell::ClientStateRequest::Maximize,
            true,
            true,
        ) {
            return;
        }
        self.set_toplevel_maximized(surface.wl_surface(), true, true);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if !self.client_state_request_allowed(
            surface.wl_surface(),
            crate::shell::ClientStateRequest::Maximize,
            false,
            true,
        ) {
            return;
        }
        self.set_toplevel_maximized(surface.wl_surface(), false, true);
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if !self.client_state_request_allowed(
            surface.wl_surface(),
            crate::shell::ClientStateRequest::Minimize,
            true,
            false,
        ) {
            return;
        }
        self.set_toplevel_minimized(surface.wl_surface(), true);
    }

    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        let popup = PopupKind::Xdg(surface.clone());
        let Ok(root) = find_popup_root_surface(&popup) else {
            debug!(
                surface = ?surface.wl_surface().id(),
                ?serial,
                "denied XDG popup grab without a live root"
            );
            return;
        };
        if self.is_session_locked() {
            debug!(
                surface = ?surface.wl_surface().id(),
                "dismissed XDG popup grab while the session is locked"
            );
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }
        let selected_output = self.shell.selected_output_name().map(str::to_owned);
        let keyboard_grab = self
            .shell
            .is_focused_toplevel(&root)
            .then_some(true)
            .or_else(|| {
                self.layers
                    .popup_grab_keyboard(&root, selected_output.as_deref())
            });
        if !self.input.recognizes_serial(serial, &root.id()) || keyboard_grab.is_none() {
            debug!(
                surface = ?surface.wl_surface().id(),
                root = ?root.id(),
                ?serial,
                "denied stale or unfocused XDG popup grab"
            );
            return;
        }

        let seat = self.seat.clone();
        match self
            .popup_manager
            .grab_popup(root.clone().into(), popup, &seat, serial)
        {
            Ok(grab) => {
                self.suspend_pointer_interactions(
                    super::pointer_extensions::PointerSuspension::Grab,
                    smithay::backend::input::InputTime::now(),
                );
                let pointer = self.pointer.clone();
                pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
                if keyboard_grab == Some(true) {
                    self.suspend_input_method_for_popup_grab();
                    let keyboard = self.keyboard.clone();
                    keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
                }
                self.popup_grab = Some(super::ActivePopupGrab { root, grab });
                trace!(
                    surface = ?surface.wl_surface().id(),
                    ?serial,
                    keyboard = keyboard_grab == Some(true),
                    "accepted XDG popup grab"
                );
            }
            Err(error) => debug!(
                surface = ?surface.wl_surface().id(),
                ?serial,
                %error,
                "denied XDG popup grab"
            ),
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let constraint = self.layers.popup_constraint(&surface);
        self.shell
            .reposition_popup(&surface, positioner, token, constraint);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let was_visible = self.shell.surface_is_visible(surface.wl_surface());
        let close_pointer = self.close_focus_pointer(surface.wl_surface());
        self.cancel_window_grab_for_surface(surface.wl_surface());
        self.dismiss_popups_for_root(surface.wl_surface());
        if let Some(surface) = self.shell.remove_toplevel(&surface, close_pointer) {
            self.leave_surface_outputs(&surface);
            self.repair_keyboard_focus();
            self.sync_foreign_toplevel_protocol();
            self.sync_workspace_protocol();
            self.repair_pointer();
            self.redraw_requested |= was_visible;
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        // the scene already misses a destroyed popup, so it cannot tell whether one was visible
        let was_mapped = self.shell.popup_is_mapped(surface.wl_surface());
        self.layers.remove_popup(surface.wl_surface());
        if let Some(surface) = self.shell.remove_popup(&surface) {
            self.leave_surface_tree_outputs(&surface);
            self.repair_pointer();
            self.redraw_requested |= was_mapped;
        }
    }
}

impl XdgDialogHandler for State {
    fn dialog_hint_changed(&mut self, surface: ToplevelSurface, hint: ToplevelDialogHint) {
        let changed = hint == ToplevelDialogHint::Modal
            && self.shell.toplevel_has_parent(surface.wl_surface())
            && self.shell.set_dialog_floating(surface.wl_surface());
        if changed {
            self.repair_pointer();
        }
        self.redraw_requested = true;
    }
}
