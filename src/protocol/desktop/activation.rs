use std::time::Duration;

use smithay::{
    delegate_xdg_activation,
    input::Seat,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::xdg_activation::{
        XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
    },
};
use tracing::debug;

use super::State;

const TOKEN_MAX_AGE: Duration = Duration::from_secs(10);
const TOKEN_LIMIT: usize = 64;

struct UrgentOnlyMarker;

impl State {
    pub(in crate::protocol) fn consume_x11_startup_activation(
        &mut self,
        startup_id: Option<String>,
    ) -> bool {
        let Some(startup_id) = startup_id else {
            return false;
        };
        let token = XdgActivationToken::from(startup_id);
        let accepted = self.activation.data_for_token(&token).is_some_and(|data| {
            data.timestamp.elapsed() <= TOKEN_MAX_AGE
                && data.user_data.get::<UrgentOnlyMarker>().is_none()
        });
        self.activation.remove_token(&token);
        accepted
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        if self.is_session_locked() {
            debug!("denied XDG activation token while the session is locked");
            return false;
        }
        self.activation
            .retain_tokens(|_, known| known.timestamp.elapsed() <= TOKEN_MAX_AGE);
        if self.activation.tokens().count() >= TOKEN_LIMIT {
            debug!("denied XDG activation token because the bounded pool is full");
            return false;
        }
        let Some((serial, seat_resource)) = data.serial.as_ref() else {
            data.user_data.insert_if_missing(|| UrgentOnlyMarker);
            return true;
        };
        if Seat::<State>::from_resource(seat_resource).is_none() {
            debug!("denied XDG activation token for an unknown seat");
            return false;
        }
        let Some(surface) = data.surface.as_ref() else {
            debug!("denied XDG activation token without a source surface");
            return false;
        };
        let accepted = self.input.recognizes_serial(*serial, &surface.id());
        if !accepted {
            debug!(
                ?serial,
                surface = ?surface.id(),
                "denied XDG activation token with a stale or foreign serial"
            );
        }
        accepted
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        token_data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.activation.remove_token(&token);
        if self.is_session_locked() {
            debug!(surface = ?surface.id(), "ignored XDG activation while the session is locked");
            return;
        }
        if token_data.timestamp.elapsed() > TOKEN_MAX_AGE {
            debug!(surface = ?surface.id(), "ignored stale XDG activation request");
            return;
        }
        if token_data.user_data.get::<UrgentOnlyMarker>().is_some() {
            let (managed, changed) = self.shell.mark_toplevel_urgent(&surface);
            if !managed {
                debug!(
                    surface = ?surface.id(),
                    "ignored urgency request for an unmanaged surface"
                );
                return;
            }
            self.redraw_requested |= changed;
            return;
        }
        let (managed, change) = self.shell.activate_toplevel(&surface);
        if !managed {
            debug!(
                surface = ?surface.id(),
                "ignored XDG activation for an unmanaged surface"
            );
            return;
        }
        self.cancel_window_grab();
        self.layers.clear_on_demand_focus();
        self.apply_keyboard_focus(change);
        self.sync_surface_output_membership();
        self.repair_pointer();
        self.redraw_requested = true;
    }
}

delegate_xdg_activation!(State);
