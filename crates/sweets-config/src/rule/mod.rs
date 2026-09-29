mod identity;
pub(crate) mod lua;
mod policy;

use std::sync::Arc;

use crate::{AppearancePolicy, PopupAppearancePolicy, StringMatch};

pub use identity::{ViewBackend, ViewIdentity};
pub use policy::{
    CLOSE_PROTECTION_MAX_MS, DecorationPreference, OnActivate, OpeningPolicy, RuleLength,
    RulePosition, RuleResolutionError, RuleSize, WINDOW_RULE_GEOMETRY_MAX, WindowAnchor,
    WindowStacking,
};

/// maximum number of window rules retained by one resolved configuration
pub const WINDOW_RULE_LIMIT: usize = 128;
/// maximum total UTF-8 bytes retained by one window-rule set
pub const WINDOW_RULE_AGGREGATE_BYTES: usize = 32 * 1024;
/// maximum exclusion clauses one window rule may declare
pub const WINDOW_RULE_EXCLUDE_LIMIT: usize = 16;

/// bounded predicates for one clause of a window rule
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RulePredicates {
    pub(crate) backend: Option<ViewBackend>,
    pub(crate) app_id: Option<StringMatch>,
    pub(crate) title: Option<StringMatch>,
    pub(crate) dialog: Option<bool>,
    pub(crate) transient: Option<bool>,
    pub(crate) at_startup: Option<bool>,
}

impl RulePredicates {
    /// required backend, or any backend when omitted
    pub fn backend(&self) -> Option<ViewBackend> {
        self.backend
    }

    /// required predicate over the shared app ID
    pub fn app_id(&self) -> Option<&StringMatch> {
        self.app_id.as_ref()
    }

    /// required predicate over the initial title
    pub fn title(&self) -> Option<&StringMatch> {
        self.title.as_ref()
    }

    /// required dialog fact
    pub fn dialog(&self) -> Option<bool> {
        self.dialog
    }

    /// required transient fact
    pub fn transient(&self) -> Option<bool> {
        self.transient
    }

    /// required startup-window fact
    pub fn at_startup(&self) -> Option<bool> {
        self.at_startup
    }

    /// whether every predicate this clause declares accepts an opening identity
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
            && self
                .at_startup
                .is_none_or(|at_startup| at_startup == identity.at_startup())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.backend.is_none()
            && self.app_id.is_none()
            && self.title.is_none()
            && self.dialog.is_none()
            && self.transient.is_none()
            && self.at_startup.is_none()
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.app_id.as_ref().map_or(0, StringMatch::owned_bytes)
            + self.title.as_ref().map_or(0, StringMatch::owned_bytes)
    }
}

/// the required and excluded predicates of one window rule
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleMatcher {
    require: RulePredicates,
    exclude: Box<[RulePredicates]>,
}

impl RuleMatcher {
    pub(crate) fn new(
        require: RulePredicates,
        exclude: Vec<RulePredicates>,
    ) -> Result<Self, String> {
        if require.is_empty() && exclude.is_empty() {
            return Err("requires at least one matcher or exclusion".to_owned());
        }
        if exclude.len() > WINDOW_RULE_EXCLUDE_LIMIT {
            return Err(format!("exclusions exceed {WINDOW_RULE_EXCLUDE_LIMIT}"));
        }
        Ok(Self {
            require,
            exclude: exclude.into(),
        })
    }

    /// predicates an identity must satisfy for this rule to apply
    pub fn require(&self) -> &RulePredicates {
        &self.require
    }

    /// clauses that skip this rule, each complete in itself
    pub fn exclude(&self) -> &[RulePredicates] {
        &self.exclude
    }

    /// whether this bounded matcher accepts an opening identity
    pub fn matches(&self, identity: &ViewIdentity) -> bool {
        self.require.matches(identity)
            && !self.exclude.iter().any(|clause| clause.matches(identity))
    }

    /// which exclusion skipped a rule whose required predicates accepted
    pub fn excluded_by(&self, identity: &ViewIdentity) -> Option<usize> {
        if !self.require.matches(identity) {
            return None;
        }
        self.exclude
            .iter()
            .position(|clause| clause.matches(identity))
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.require.owned_bytes()
            + self
                .exclude
                .iter()
                .map(RulePredicates::owned_bytes)
                .sum::<usize>()
    }
}

/// one validated rule with independently applied opening and live properties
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

    /// exact predicates used by this rule
    pub fn matcher(&self) -> &RuleMatcher {
        &self.matcher
    }

    /// opening properties contributed when this rule matches
    pub fn policy(&self) -> &OpeningPolicy {
        &self.opening_policy
    }

    /// live appearance properties contributed when this rule matches
    pub fn appearance_policy(&self) -> AppearancePolicy {
        self.appearance_policy
    }

    /// live popup appearance properties contributed when this rule matches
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

/// resolves one immutable opening decision from ordered validated rules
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

#[cfg(test)]
mod special_tests {
    use std::path::Path;

    use crate::{ViewIdentity, load_source};

    fn load(source: &str) -> Result<crate::Config, String> {
        load_source(Path::new("/test/special-rule.lua"), source.as_bytes())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn special_rule_rejects_invalid_names_and_conflicting_declarations() {
        for source in [
            r#"sweets.window_rule({ app_id = "app", special = "bad name" })"#,
            r#"sweets.window_rule({ app_id = "app", special = "notes", workspace = 2 })"#,
            r#"sweets.window_rule({ app_id = "app", special = "notes", monitor = "DP-1" })"#,
            r#"sweets.window_rule({ app_id = "app", special = "notes", pin = true })"#,
        ] {
            assert!(load(source).is_err(), "accepted {source}");
        }
    }

    #[test]
    fn later_special_destination_wins_without_changing_existing_workspace_monitor_conflict() {
        let config = load(
            r#"
                sweets.window_rule({ app_id = "app", workspace = 2 })
                sweets.window_rule({ app_id = "app", special = "notes" })
            "#,
        )
        .expect("valid rules");
        let identity = ViewIdentity::xdg(Some("app".to_owned()), None, false, false);
        let policy = config
            .resolve_opening_policy(&identity)
            .expect("resolved policy");
        assert_eq!(policy.special().map(|name| name.as_str()), Some("notes"));
        assert_eq!(policy.workspace(), None);
        assert_eq!(
            config.special_names().last().map(|name| name.as_str()),
            Some("notes")
        );

        let conflict = load(
            r#"
                sweets.window_rule({ app_id = "app", workspace = 2 })
                sweets.window_rule({ app_id = "app", monitor = "DP-1" })
            "#,
        )
        .expect("declarations are individually valid");
        assert!(conflict.resolve_opening_policy(&identity).is_err());
    }
}
