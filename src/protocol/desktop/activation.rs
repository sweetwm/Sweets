use std::time::Duration;

use smithay::{
    input::Seat,
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::xdg_activation::{
        XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
    },
};
use sweets_config::OnActivate;
use tracing::debug;

use super::State;

const TOKEN_MAX_AGE: Duration = Duration::from_secs(10);
const TOKEN_LIMIT: usize = 64;

struct UrgentOnlyMarker;

/// what one accepted activation request does to its target window
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::protocol) enum ActivationOutcome {
    /// drop the request without touching focus or urgency
    Ignore,
    /// mark the target urgent
    Urgency,
    /// focus the target
    Focus,
}

impl ActivationOutcome {
    /// resolve one request against the target's retained window rule
    pub(in crate::protocol) fn resolve(rule: Option<OnActivate>, authorized: bool) -> Self {
        match rule {
            Some(OnActivate::Ignore) => Self::Ignore,
            Some(OnActivate::SetUrgent) => Self::Urgency,
            Some(OnActivate::Focus) => Self::Focus,
            None if authorized => Self::Focus,
            None => Self::Urgency,
        }
    }

    /// whether a rule changed this request's outcome, for diagnostics
    pub(in crate::protocol) fn overrode(self, authorized: bool) -> bool {
        self != Self::resolve(None, authorized)
    }
}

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
        let rule = self.shell.activation_policy(&surface);
        let authorized = token_data.user_data.get::<UrgentOnlyMarker>().is_none();
        let outcome = ActivationOutcome::resolve(rule, authorized);
        if outcome.overrode(authorized) {
            debug!(
                surface = ?surface.id(),
                rule = rule.map(OnActivate::as_str),
                authorized,
                "window rule overrode the XDG activation outcome"
            );
        }
        match outcome {
            ActivationOutcome::Ignore => {}
            ActivationOutcome::Urgency => {
                let (managed, changed) = self.shell.mark_toplevel_urgent(&surface);
                if !managed {
                    debug!(
                        surface = ?surface.id(),
                        "ignored urgency request for an unmanaged surface"
                    );
                    return;
                }
                self.redraw_requested |= changed;
            }
            ActivationOutcome::Focus => {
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
    }
}

#[cfg(test)]
mod tests {
    use sweets_config::OnActivate;

    use super::ActivationOutcome;

    #[test]
    fn a_rule_replaces_only_the_request_derived_choice() {
        // no rule keeps today's behavior: a recognized seat serial focuses,
        // and a request without one degrades to urgency
        for authorized in [false, true] {
            let expected = if authorized {
                ActivationOutcome::Focus
            } else {
                ActivationOutcome::Urgency
            };
            assert_eq!(ActivationOutcome::resolve(None, authorized), expected);
            assert!(!ActivationOutcome::resolve(None, authorized).overrode(authorized));

            // each rule is authoritative against both kinds of request, and
            // reports an override exactly when it changed the outcome
            for (rule, outcome) in [
                (OnActivate::Ignore, ActivationOutcome::Ignore),
                (OnActivate::SetUrgent, ActivationOutcome::Urgency),
                (OnActivate::Focus, ActivationOutcome::Focus),
            ] {
                let resolved = ActivationOutcome::resolve(Some(rule), authorized);
                assert_eq!(resolved, outcome, "{rule:?} with authorized={authorized}");
                assert_eq!(resolved.overrode(authorized), resolved != expected);
            }
        }
    }
}
