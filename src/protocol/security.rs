use smithay::{
    delegate_security_context,
    reexports::wayland_server::Client,
    wayland::security_context::{
        SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
    },
};
use tracing::warn;

use super::{ConnectionData, State};

const SECURITY_CONTEXT_LIMIT: usize = 16;

pub(super) fn client_is_unrestricted(client: &Client) -> bool {
    client
        .get_data::<ConnectionData>()
        .is_some_and(|data| !data.restricted)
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
