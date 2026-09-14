mod identity;
pub(crate) mod lua;
mod policy;

use std::sync::Arc;

use crate::{AppearancePolicy, PopupAppearancePolicy, StringMatch};

pub use identity::{ViewBackend, ViewIdentity};
pub use policy::{
    OnActivate, OpeningPolicy, RuleLength, RulePosition, RuleResolutionError, RuleSize,
    WINDOW_RULE_GEOMETRY_MAX, WindowAnchor, WindowStacking,
};

/// maximum number of window rules retained by one resolved configuration.
pub const WINDOW_RULE_LIMIT: usize = 128;
/// maximum total UTF-8 bytes retained by one window-rule set.
pub const WINDOW_RULE_AGGREGATE_BYTES: usize = 32 * 1024;
/// bounded predicates for one window rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleMatcher {
    backend: Option<ViewBackend>,
    app_id: Option<StringMatch>,
    title: Option<StringMatch>,
    dialog: Option<bool>,
    transient: Option<bool>,
}

impl RuleMatcher {
    pub(crate) fn new(
        backend: Option<ViewBackend>,
        app_id: Option<StringMatch>,
        title: Option<StringMatch>,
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

    /// required backend, or any backend when omitted.
    pub fn backend(&self) -> Option<ViewBackend> {
        self.backend
    }

    /// required predicate over the shared app ID.
    pub fn app_id(&self) -> Option<&StringMatch> {
        self.app_id.as_ref()
    }

    /// required predicate over the initial title.
    pub fn title(&self) -> Option<&StringMatch> {
        self.title.as_ref()
    }

    /// required dialog fact.
    pub fn dialog(&self) -> Option<bool> {
        self.dialog
    }

    /// required transient fact.
    pub fn transient(&self) -> Option<bool> {
        self.transient
    }

    /// whether this bounded matcher accepts an opening identity.
    pub fn matches(&self, identity: &ViewIdentity) -> bool {
        self.backend
            .is_none_or(|backend| backend == identity.backend())
            && self.app_id.as_ref().is_none_or(|app_id| {
                identity
                    .app_id()
                    .is_some_and(|subject| app_id.matches(subject))
            })
            && self.title.as_ref().is_none_or(|title| {
                identity
                    .title()
                    .is_some_and(|subject| title.matches(subject))
            })
            && self.dialog.is_none_or(|dialog| dialog == identity.dialog())
            && self
                .transient
                .is_none_or(|transient| transient == identity.transient())
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.app_id.as_ref().map_or(0, StringMatch::owned_bytes)
            + self.title.as_ref().map_or(0, StringMatch::owned_bytes)
    }
}

/// one validated rule with independently applied opening and live properties.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowRule {
    pub(crate) matcher: RuleMatcher,
    opening_policy: OpeningPolicy,
    pub(crate) appearance_policy: AppearancePolicy,
    pub(crate) popup_policy: PopupAppearancePolicy,
}

impl WindowRule {
    pub(crate) fn new(
        matcher: RuleMatcher,
        opening_policy: OpeningPolicy,
        appearance_policy: AppearancePolicy,
        popup_policy: PopupAppearancePolicy,
    ) -> Self {
        Self {
            matcher,
            opening_policy,
            appearance_policy,
            popup_policy,
        }
    }

    /// exact predicates used by this rule.
    pub fn matcher(&self) -> &RuleMatcher {
        &self.matcher
    }

    /// opening properties contributed when this rule matches.
    pub fn policy(&self) -> &OpeningPolicy {
        &self.opening_policy
    }

    /// live appearance properties contributed when this rule matches.
    pub fn appearance_policy(&self) -> AppearancePolicy {
        self.appearance_policy
    }

    /// live popup appearance properties contributed when this rule matches.
    pub fn popup_policy(&self) -> PopupAppearancePolicy {
        self.popup_policy
    }

    fn owned_bytes(&self) -> usize {
        self.matcher.owned_bytes() + self.opening_policy.owned_bytes()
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

/// resolves one immutable opening decision from ordered validated rules.
pub fn resolve_opening_policy(
    rules: &[WindowRule],
    identity: &ViewIdentity,
) -> Result<OpeningPolicy, RuleResolutionError> {
    let mut resolved = OpeningPolicy::default();
    for rule in rules {
        if rule.matcher.matches(identity) {
            resolved.overlay(&rule.opening_policy);
        }
    }
    resolved.finish()
}
