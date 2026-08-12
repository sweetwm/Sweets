use std::sync::Arc;

use crate::{BlurMode, RuleMatcher, ViewIdentity};

/// Maximum number of live appearance rules retained by one configuration.
pub const APPEARANCE_RULE_LIMIT: usize = 128;
/// Maximum total UTF-8 bytes retained by one appearance-rule set.
pub const APPEARANCE_RULE_AGGREGATE_BYTES: usize = 32 * 1024;

/// Finite whole-content opacity selected by Sweets policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewOpacity(f32);

impl ViewOpacity {
    /// Fully transparent content.
    pub const TRANSPARENT: Self = Self(0.0);
    /// Fully opaque compositor policy.
    pub const OPAQUE: Self = Self(1.0);

    /// Validates a finite value in the inclusive `0.0..=1.0` range.
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(Self(value as f32))
    }

    /// Renderer multiplier.
    pub fn value(self) -> f32 {
        self.0
    }
}

// ViewOpacity can contain only finite values, so its equality is reflexive.
impl Eq for ViewOpacity {}

impl Default for ViewOpacity {
    fn default() -> Self {
        Self::OPAQUE
    }
}

/// Effective live compositor appearance for one managed view.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ViewAppearance {
    opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
}

impl ViewAppearance {
    /// Whole-content opacity applied to the managed root surface tree.
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// Optional compositor force/veto selected by matching rules.
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view mode override.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }
}

/// Properties contributed by one matching live appearance rule.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppearancePolicy {
    opacity: Option<ViewOpacity>,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
}

impl AppearancePolicy {
    pub(crate) fn new(
        opacity: Option<ViewOpacity>,
        blur: Option<bool>,
        blur_mode: Option<BlurMode>,
    ) -> Self {
        Self {
            opacity,
            blur,
            blur_mode,
        }
    }

    /// Optional whole-content opacity contributed by this rule.
    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    /// Optional compositor force/veto contributed by this rule.
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view blur mode contributed by this rule.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }
}

/// One validated live appearance rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppearanceRule {
    matcher: RuleMatcher,
    policy: AppearancePolicy,
}

impl AppearanceRule {
    pub(crate) fn new(matcher: RuleMatcher, policy: AppearancePolicy) -> Self {
        Self { matcher, policy }
    }

    /// Exact predicates used by this rule.
    pub fn matcher(&self) -> &RuleMatcher {
        &self.matcher
    }

    /// Appearance properties contributed when this rule matches.
    pub fn policy(&self) -> AppearancePolicy {
        self.policy
    }

    fn owned_bytes(&self) -> usize {
        self.matcher.owned_bytes()
    }
}

#[derive(Default)]
pub(crate) struct AppearanceRuleBuilder {
    rules: Vec<AppearanceRule>,
    owned_bytes: usize,
}

impl AppearanceRuleBuilder {
    pub(crate) fn push(&mut self, rule: AppearanceRule) -> Result<(), String> {
        if self.rules.len() == APPEARANCE_RULE_LIMIT {
            return Err(format!(
                "appearance rule count exceeds {APPEARANCE_RULE_LIMIT}"
            ));
        }
        let owned_bytes = self
            .owned_bytes
            .checked_add(rule.owned_bytes())
            .ok_or_else(|| "appearance rule byte count overflowed".to_owned())?;
        if owned_bytes > APPEARANCE_RULE_AGGREGATE_BYTES {
            return Err(format!(
                "appearance rules exceed the {APPEARANCE_RULE_AGGREGATE_BYTES}-byte aggregate limit"
            ));
        }
        self.owned_bytes = owned_bytes;
        self.rules.push(rule);
        Ok(())
    }

    pub(crate) fn finish(self) -> Arc<[AppearanceRule]> {
        self.rules.into()
    }
}

/// Resolves effective appearance from ordered validated rules.
pub fn resolve_view_appearance(
    rules: &[AppearanceRule],
    identity: &ViewIdentity,
) -> ViewAppearance {
    let mut resolved = ViewAppearance::default();
    for rule in rules {
        if rule.matcher.matches(identity) {
            if let Some(opacity) = rule.policy.opacity {
                resolved.opacity = opacity;
            }
            if let Some(blur) = rule.policy.blur {
                resolved.blur = Some(blur);
            }
            if let Some(mode) = rule.policy.blur_mode {
                resolved.blur_mode = Some(mode);
            }
        }
    }
    resolved
}
