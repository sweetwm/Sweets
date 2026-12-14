mod identity;
pub(crate) mod lua;
mod matcher;
mod pinch;
mod policy;
pub use pinch::PinchFactor;

use std::sync::Arc;

use crate::{AppearancePolicy, PopupAppearancePolicy};

pub use identity::{SandboxIdentity, ViewBackend, ViewIdentity};
pub use matcher::{RuleMatcher, RulePredicates};
pub use policy::{
    CLOSE_PROTECTION_MAX_MS, DecorationPreference, OnActivate, OpeningPolicy, RuleLength,
    RulePosition, RuleResolutionError, RuleSize, WINDOW_RULE_GEOMETRY_MAX, WindowAnchor,
    WindowGroupRule, WindowStacking,
};

/// maximum number of window rules retained by one resolved configuration
pub const WINDOW_RULE_LIMIT: usize = 128;
/// maximum total UTF-8 bytes retained by one window-rule set
pub const WINDOW_RULE_AGGREGATE_BYTES: usize = 32 * 1024;
/// maximum exclusion clauses one window rule may declare
pub const WINDOW_RULE_EXCLUDE_LIMIT: usize = 16;

/// one validated rule with independently applied opening and live properties
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowRule {
    pub(crate) matcher: RuleMatcher,
    opening_policy: OpeningPolicy,
    pub(crate) appearance_policy: AppearancePolicy,
    pub(crate) popup_policy: PopupAppearancePolicy,
    tearing: Option<bool>,
}

impl WindowRule {
    pub(crate) fn new(
        matcher: RuleMatcher,
        opening_policy: OpeningPolicy,
        appearance_policy: AppearancePolicy,
        popup_policy: PopupAppearancePolicy,
        tearing: Option<bool>,
    ) -> Self {
        Self {
            matcher,
            opening_policy,
            appearance_policy,
            popup_policy,
            tearing,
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

    /// live tearing preference contributed by this rule
    pub fn tearing(&self) -> Option<bool> {
        self.tearing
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

/// resolves the last matching explicit live tearing preference
pub fn resolve_tearing(rules: &[WindowRule], identity: &ViewIdentity) -> Option<bool> {
    rules
        .iter()
        .rev()
        .find_map(|rule| rule.tearing().filter(|_| rule.matcher().matches(identity)))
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
    fn tearing_uses_the_last_matching_explicit_live_rule() {
        let config = load(
            r#"
                sweets.monitor("DP-1", { allow_tearing = true })
                sweets.window_rule({ app_id = "game", tearing = true })
                sweets.window_rule({ title = "Menu", tearing = false })
                sweets.window_rule({ app_id = "game", opacity = 1 })
            "#,
        )
        .expect("valid rules");
        for (app, title, expected) in [
            ("game", "Play", Some(true)),
            ("game", "Menu", Some(false)),
            ("other", "Menu", Some(false)),
            ("other", "Play", None),
        ] {
            let identity =
                ViewIdentity::xdg(Some(app.to_owned()), Some(title.to_owned()), false, false);
            assert_eq!(
                super::resolve_tearing(config.window_rules(), &identity),
                expected
            );
        }
        assert!(load(r#"sweets.monitor("DP-1", { allow_tearing = "true" })"#).is_err());
        assert!(load(r#"sweets.window_rule({ app_id = "game", tearing = 1 })"#).is_err());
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
