use smithay::{
    delegate_security_context,
    reexports::wayland_server::Client,
    wayland::security_context::{
        SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
    },
};
use tracing::warn;

use crate::compositor::xwayland::InternalXWaylandIdentity;
use crate::protocol::{ConnectionData, State};
use smithay::xwayland::XWaylandClientData;

const SECURITY_CONTEXT_LIMIT: usize = 16;

pub(in crate::protocol) fn client_is_unrestricted(client: &Client) -> bool {
    client
        .get_data::<ConnectionData>()
        .is_some_and(|data| connection_is_unrestricted(data.restricted))
}

pub(in crate::protocol) fn client_can_use_explicit_sync(client: &Client) -> bool {
    if client_is_unrestricted(client) {
        return true;
    }
    client
        .get_data::<XWaylandClientData>()
        .and_then(|data| data.user_data().get::<InternalXWaylandIdentity>())
        .is_some_and(|identity| identity.generation() > 0)
}

fn connection_is_unrestricted(restricted: bool) -> bool {
    !restricted
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        if self.security_context_count == SECURITY_CONTEXT_LIMIT {
            warn!("discarded security-context listener because the session limit was reached");
            return;
        }
        self.security_context_count += 1;
        self.pending_security_contexts.push((source, context));
    }
}

delegate_security_context!(State);

#[cfg(test)]
mod tests {
    use super::connection_is_unrestricted;

    #[test]
    fn observation_globals_are_hidden_from_restricted_connections() {
        assert!(connection_is_unrestricted(false));
        assert!(!connection_is_unrestricted(true));
    }
}
