use std::rc::Rc;

use smithay::{
    reexports::wayland_server::Client,
    wayland::security_context::{
        SecurityContext, SecurityContextHandler, SecurityContextListenerSource,
    },
};
use sweets_config::{PermissionProtocol, PermissionSet};
use tracing::{debug, info, warn};

use crate::compositor::xwayland::InternalXWaylandIdentity;
use crate::protocol::{ConnectionData, State, responsiveness::ClientProcess};
use smithay::xwayland::XWaylandClientData;

/// open listeners at once; a closed one gives its place back
const SECURITY_CONTEXT_LIMIT: usize = 16;

/// a committed security context that is not listening yet
pub(crate) struct PendingSecurityContext {
    pub(crate) source: SecurityContextListenerSource,
    pub(crate) context: SecurityContext,
    /// counts toward `SECURITY_CONTEXT_LIMIT` until it is dropped
    pub(crate) slot: Rc<()>,
}

pub(in crate::protocol) fn client_is_unrestricted(client: &Client) -> bool {
    client
        .get_data::<ConnectionData>()
        .is_some_and(|data| connection_is_unrestricted(data.restricted))
}

/// whether a client may see the globals of one privileged protocol group
pub(in crate::protocol) fn client_may_use(client: &Client, protocol: PermissionProtocol) -> bool {
    client.get_data::<ConnectionData>().is_some_and(|data| {
        connection_is_unrestricted(data.restricted) && data.permissions.contains(protocol)
    })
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

impl State {
    /// whether a configuration's policy differs from the one read at startup
    pub(crate) fn permission_policy_differs(
        &self,
        candidate: &sweets_config::PermissionPolicy,
    ) -> bool {
        candidate != &self.enforced_permissions
    }

    /// resolves the groups a newly connected client may bind
    pub(in crate::protocol) fn resolve_client_permissions(
        &self,
        process: Option<&ClientProcess>,
    ) -> PermissionSet {
        let policy = &self.enforced_permissions;
        if !policy.enforce() {
            return PermissionSet::ALL;
        }
        let program = process.and_then(ClientProcess::executable);
        let granted = policy.grants(program.as_deref());
        let pid = process.map(ClientProcess::pid);
        let program = program.as_deref().unwrap_or("<unknown>");
        if granted == PermissionSet::ALL {
            debug!(
                program,
                ?pid,
                "permission policy grants every privileged protocol"
            );
        } else {
            info!(
                program,
                ?pid,
                denied = %protocol_names(granted.complement()),
                allowed = %protocol_names(granted),
                "permission policy hides privileged protocols from a client"
            );
        }
        granted
    }
}

/// states once whether this session enforces a permission policy
pub(in crate::protocol) fn log_startup_policy(policy: &sweets_config::PermissionPolicy) {
    if policy.enforce() {
        info!(
            rules = policy.rules().len(),
            "permission policy enforced; changing it needs a restart"
        );
    } else if !policy.rules().is_empty() {
        info!(
            rules = policy.rules().len(),
            "permission rules are declared but not enforced"
        );
    }
}

fn protocol_names(set: PermissionSet) -> String {
    if set.is_empty() {
        return "none".to_owned();
    }
    set.iter()
        .map(PermissionProtocol::name)
        .collect::<Vec<_>>()
        .join(",")
}

impl SecurityContextHandler for State {
    fn context_created(&mut self, source: SecurityContextListenerSource, context: SecurityContext) {
        // the state holds one reference itself
        if Rc::strong_count(&self.security_context_slots) > SECURITY_CONTEXT_LIMIT {
            warn!(
                limit = SECURITY_CONTEXT_LIMIT,
                "discarded security-context listener because too many are open"
            );
            return;
        }
        self.pending_security_contexts.push(PendingSecurityContext {
            source,
            context,
            slot: Rc::clone(&self.security_context_slots),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::connection_is_unrestricted;

    #[test]
    fn observation_globals_are_hidden_from_restricted_connections() {
        assert!(connection_is_unrestricted(false));
        assert!(!connection_is_unrestricted(true));
    }
}
