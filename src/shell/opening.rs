use sweets_config::{
    OpeningPolicy, RuleResolutionError, ViewIdentity, WindowRule, resolve_opening_policy,
};
use tracing::{debug, warn};

use super::ShellState;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct OpeningDecision {
    identity: ViewIdentity,
    policy: OpeningPolicy,
    allow_transient_reassignment: bool,
}

impl OpeningDecision {
    pub(super) fn resolve(
        rules: &[WindowRule],
        identity: ViewIdentity,
    ) -> (Self, Option<RuleResolutionError>) {
        let allow_transient_reassignment = rules
            .iter()
            .rev()
            .find(|rule| {
                rule.matcher().matches(&identity)
                    && (rule.policy().workspace().is_some() || rule.policy().monitor().is_some())
            })
            .is_some_and(|rule| {
                rule.matcher().dialog().is_some() || rule.matcher().transient().is_some()
            });
        match resolve_opening_policy(rules, &identity) {
            Ok(policy) => (
                Self {
                    identity,
                    policy,
                    allow_transient_reassignment,
                },
                None,
            ),
            Err(error) => (
                Self {
                    identity,
                    policy: OpeningPolicy::default(),
                    allow_transient_reassignment,
                },
                Some(error),
            ),
        }
    }

    pub(super) fn identity(&self) -> &ViewIdentity {
        &self.identity
    }

    pub(super) fn policy(&self) -> &OpeningPolicy {
        &self.policy
    }

    fn allows_workspace_reassignment(&self) -> bool {
        !self.identity.is_transient() || self.allow_transient_reassignment
    }
}

impl ShellState {
    pub(super) fn apply_opening_decision(
        &mut self,
        view: crate::desktop::ViewId,
        decision: &OpeningDecision,
        error: Option<RuleResolutionError>,
    ) {
        let identity = decision.identity();
        if let Some(error) = error {
            warn!(
                ?view,
                backend = identity.backend().as_str(),
                app_id = identity.app_id(),
                %error,
                "opening-rule resolution failed; using protocol defaults"
            );
        }
        let report = self.desktop.apply_opening_policy(
            view,
            decision.policy(),
            decision.allows_workspace_reassignment(),
        );
        if report.monitor_missing {
            warn!(
                ?view,
                monitor = decision.policy().monitor(),
                "opening-rule monitor is unavailable; retaining fallback workspace"
            );
        }
        if report.geometry_deferred {
            warn!(
                ?view,
                "opening-rule geometry could not resolve without an output work area"
            );
        }
        debug!(
            ?view,
            backend = identity.backend().as_str(),
            app_id = identity.app_id(),
            title = identity.title(),
            dialog = identity.is_dialog(),
            transient = identity.is_transient(),
            policy = ?decision.policy(),
            "resolved immutable opening policy"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sweets_config::{ViewIdentity, load_source};

    use super::OpeningDecision;

    #[test]
    fn generic_placement_keeps_transient_with_parent_but_explicit_rule_can_reassign() {
        let identity = ViewIdentity::xdg(Some("dialog".to_owned()), None, true, true);
        let generic = load_source(
            Path::new("/test/generic.lua"),
            br#"sweets.rule({ app_id = "dialog", workspace = 2 })"#,
        )
        .unwrap_or_else(|error| panic!("generic rule should load: {error}"));
        let (generic, error) = OpeningDecision::resolve(generic.window_rules(), identity.clone());
        assert!(error.is_none());
        assert!(!generic.allows_workspace_reassignment());

        let explicit = load_source(
            Path::new("/test/explicit.lua"),
            br#"sweets.rule({ transient = true, workspace = 2 })"#,
        )
        .unwrap_or_else(|error| panic!("explicit transient rule should load: {error}"));
        let (explicit, error) = OpeningDecision::resolve(explicit.window_rules(), identity);
        assert!(error.is_none());
        assert!(explicit.allows_workspace_reassignment());
    }
}
