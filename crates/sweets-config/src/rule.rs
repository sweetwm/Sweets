mod identity;
mod policy;

use std::sync::Arc;

pub use identity::{ViewBackend, ViewIdentity};
pub use policy::{
    OpeningPolicy, RuleLength, RulePosition, RuleResolutionError, RuleSize,
    WINDOW_RULE_GEOMETRY_MAX, WindowAnchor, WindowStacking,
};

/// Maximum number of opening rules retained by one resolved configuration.
pub const WINDOW_RULE_LIMIT: usize = 128;
/// Maximum total UTF-8 bytes retained by one opening-rule set.
pub const WINDOW_RULE_AGGREGATE_BYTES: usize = 32 * 1024;
/// Exact, case-sensitive predicates for one opening rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleMatcher {
    backend: Option<ViewBackend>,
    app_id: Option<String>,
    title: Option<String>,
    dialog: Option<bool>,
    transient: Option<bool>,
}

impl RuleMatcher {
    pub(crate) fn new(
        backend: Option<ViewBackend>,
        app_id: Option<String>,
        title: Option<String>,
        dialog: Option<bool>,
        transient: Option<bool>,
    ) -> Result<Self, String> {
        if backend.is_none()
            && app_id.is_none()
            && title.is_none()
            && dialog.is_none()
            && transient.is_none()
        {
            return Err("window rule requires at least one matcher".to_owned());
        }
        Ok(Self {
            backend,
            app_id,
            title,
            dialog,
            transient,
        })
    }

    /// Required backend, or any backend when omitted.
    pub fn backend(&self) -> Option<ViewBackend> {
        self.backend
    }

    /// Required exact shared app ID.
    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }

    /// Required exact initial title.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Required dialog fact.
    pub fn dialog(&self) -> Option<bool> {
        self.dialog
    }

    /// Required transient fact.
    pub fn transient(&self) -> Option<bool> {
        self.transient
    }

    /// Whether this exact bounded matcher accepts an opening identity.
    pub fn matches(&self, identity: &ViewIdentity) -> bool {
        self.backend
            .is_none_or(|backend| backend == identity.backend())
            && self
                .app_id
                .as_deref()
                .is_none_or(|app_id| Some(app_id) == identity.app_id())
            && self
                .title
                .as_deref()
                .is_none_or(|title| Some(title) == identity.title())
            && self.dialog.is_none_or(|dialog| dialog == identity.dialog())
            && self
                .transient
                .is_none_or(|transient| transient == identity.transient())
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.app_id.as_ref().map_or(0, String::len) + self.title.as_ref().map_or(0, String::len)
    }
}

/// One validated opening rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowRule {
    matcher: RuleMatcher,
    policy: OpeningPolicy,
}

impl WindowRule {
    pub(crate) fn new(matcher: RuleMatcher, policy: OpeningPolicy) -> Self {
        Self { matcher, policy }
    }

    /// Exact predicates used by this rule.
    pub fn matcher(&self) -> &RuleMatcher {
        &self.matcher
    }

    /// Properties contributed when this rule matches.
    pub fn policy(&self) -> &OpeningPolicy {
        &self.policy
    }

    fn owned_bytes(&self) -> usize {
        self.matcher.owned_bytes() + self.policy.owned_bytes()
    }
}

#[derive(Default)]
pub(crate) struct WindowRuleBuilder {
    rules: Vec<WindowRule>,
    owned_bytes: usize,
}

impl WindowRuleBuilder {
    pub(crate) fn push(&mut self, rule: WindowRule) -> Result<(), String> {
        if self.rules.len() == WINDOW_RULE_LIMIT {
            return Err(format!("window rule count exceeds {WINDOW_RULE_LIMIT}"));
        }
        let owned_bytes = self
            .owned_bytes
            .checked_add(rule.owned_bytes())
            .ok_or_else(|| "window rule byte count overflowed".to_owned())?;
        if owned_bytes > WINDOW_RULE_AGGREGATE_BYTES {
            return Err(format!(
                "window rules exceed the {WINDOW_RULE_AGGREGATE_BYTES}-byte aggregate limit"
            ));
        }
        self.owned_bytes = owned_bytes;
        self.rules.push(rule);
        Ok(())
    }

    pub(crate) fn finish(self) -> Arc<[WindowRule]> {
        self.rules.into()
    }
}

/// Resolves one immutable opening decision from ordered validated rules.
pub fn resolve_opening_policy(
    rules: &[WindowRule],
    identity: &ViewIdentity,
) -> Result<OpeningPolicy, RuleResolutionError> {
    let mut resolved = OpeningPolicy::default();
    for rule in rules {
        if rule.matcher.matches(identity) {
            resolved.overlay(&rule.policy);
        }
    }
    resolved.finish()
}
