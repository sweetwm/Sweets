pub(crate) mod lua;

use std::sync::Arc;

use crate::{
    AppearancePolicy, BlockOut, BlockOutFrom, BlurMode, CornerRadius, DimAround, PopupAppearance,
    PopupAppearancePolicy, SlideDistance, SlideOrigin, StringMatch, ViewOpacity,
};

const LAYER_IDENTITY_NAMESPACE_BYTES: usize = 512;

/// maximum number of layer rules retained by one resolved configuration
pub const LAYER_RULE_LIMIT: usize = 128;
/// maximum total UTF-8 bytes retained by one layer-rule set
pub const LAYER_RULE_AGGREGATE_BYTES: usize = 32 * 1024;
/// maximum exclusion clauses one layer rule may declare
pub const LAYER_RULE_EXCLUDE_LIMIT: usize = 16;

/// client-alpha threshold below which forced layer blur is suppressed
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurIgnoreAlpha(f32);

impl BlurIgnoreAlpha {
    /// validates a finite value in the inclusive `0.0..=1.0` range
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(Self(value as f32))
    }

    /// renderer threshold compared with the client-composited alpha mask
    pub fn value(self) -> f32 {
        self.0
    }
}

// blurIgnoreAlpha can contain only finite values, so its equality is reflexive.
impl Eq for BlurIgnoreAlpha {}

/// stable layer-shell layer used by matching and diagnostics
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerKind {
    /// desktop background layer
    Background,
    /// content below ordinary windows
    Bottom,
    /// content above ordinary windows
    Top,
    /// highest ordinary layer-shell layer
    Overlay,
}

impl LayerKind {
    /// stable Lua-facing spelling
    pub const fn name(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Overlay => "overlay",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "background" => Some(Self::Background),
            "bottom" => Some(Self::Bottom),
            "top" => Some(Self::Top),
            "overlay" => Some(Self::Overlay),
            _ => None,
        }
    }
}

/// bounded layer-shell identity used for live rule resolution
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayerIdentity {
    namespace: String,
    layer: LayerKind,
}

impl LayerIdentity {
    /// builds a bounded identity from client-provided namespace and current layer
    pub fn new(mut namespace: String, layer: LayerKind) -> Self {
        if namespace.len() > LAYER_IDENTITY_NAMESPACE_BYTES {
            let mut end = LAYER_IDENTITY_NAMESPACE_BYTES;
            while !namespace.is_char_boundary(end) {
                end -= 1;
            }
            namespace.truncate(end);
        }
        Self { namespace, layer }
    }

    /// retained layer-shell namespace
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// current committed layer
    pub fn layer(&self) -> LayerKind {
        self.layer
    }

    /// replaces only the current layer while retaining the immutable namespace
    pub fn set_layer(&mut self, layer: LayerKind) {
        self.layer = layer;
    }
}

/// bounded predicates for one clause of a layer-shell rule
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LayerRulePredicates {
    pub(crate) namespace: Option<StringMatch>,
    pub(crate) layer: Option<LayerKind>,
}

impl LayerRulePredicates {
    /// required predicate over the namespace, or any namespace when omitted
    pub fn namespace(&self) -> Option<&StringMatch> {
        self.namespace.as_ref()
    }

    /// required current layer, or any layer when omitted
    pub fn layer(&self) -> Option<LayerKind> {
        self.layer
    }

    /// whether every predicate this clause declares accepts the layer identity
    pub fn matches(&self, identity: &LayerIdentity) -> bool {
        self.namespace
            .as_ref()
            .is_none_or(|namespace| namespace.matches(identity.namespace()))
            && self.layer.is_none_or(|layer| layer == identity.layer())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.namespace.is_none() && self.layer.is_none()
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.namespace.as_ref().map_or(0, StringMatch::owned_bytes)
    }
}

/// the required and excluded predicates of one layer-shell rule
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayerRuleMatcher {
    require: LayerRulePredicates,
    exclude: Box<[LayerRulePredicates]>,
}

impl LayerRuleMatcher {
    pub(crate) fn new(
        require: LayerRulePredicates,
        exclude: Vec<LayerRulePredicates>,
    ) -> Result<Self, String> {
        if require.is_empty() && exclude.is_empty() {
            return Err("layer rule requires at least one matcher".to_owned());
        }
        if exclude.len() > LAYER_RULE_EXCLUDE_LIMIT {
            return Err(format!(
                "layer rule exclusions exceed {LAYER_RULE_EXCLUDE_LIMIT}"
            ));
        }
        Ok(Self {
            require,
            exclude: exclude.into(),
        })
    }

    /// predicates an identity must satisfy for this rule to apply
    pub fn require(&self) -> &LayerRulePredicates {
        &self.require
    }

    /// clauses that skip this rule, each complete in itself
    pub fn exclude(&self) -> &[LayerRulePredicates] {
        &self.exclude
    }

    /// whether this bounded matcher accepts the layer identity
    pub fn matches(&self, identity: &LayerIdentity) -> bool {
        self.require.matches(identity)
            && !self.exclude.iter().any(|clause| clause.matches(identity))
    }

    fn owned_bytes(&self) -> usize {
        self.require.owned_bytes()
            + self
                .exclude
                .iter()
                .map(LayerRulePredicates::owned_bytes)
                .sum::<usize>()
    }
}

/// effective live compositor appearance for one layer-shell root
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayerAppearance {
    opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    blur_ignore_alpha: Option<BlurIgnoreAlpha>,
    shadow: Option<bool>,
    dim_around: DimAround,
    corner_radius: Option<CornerRadius>,
    animation: Option<bool>,
    animation_direction: Option<SlideOrigin>,
    animation_distance: Option<SlideDistance>,
    block_out: BlockOut,
    popups: PopupAppearance,
}

impl LayerAppearance {
    /// whole-root opacity applied to the layer root and ordinary subsurfaces
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// optional compositor force or veto selected by matching rules
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// optional per-layer-root blur-mode override
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// optional client-alpha threshold for forced blur
    pub fn blur_ignore_alpha(self) -> Option<BlurIgnoreAlpha> {
        self.blur_ignore_alpha
    }

    /// whether matching rules asked this surface to cast a drop shadow
    pub fn shadow(self) -> Option<bool> {
        self.shadow
    }

    /// the dimmer matching rules draw behind this surface
    pub fn dim_around(self) -> DimAround {
        self.dim_around
    }

    /// the visual corner radius matching rules assume for this surface
    pub fn corner_radius(self) -> Option<CornerRadius> {
        self.corner_radius
    }

    /// whether matching rules turned this surface's own animation off
    pub fn animation(self) -> Option<bool> {
        self.animation
    }

    /// where matching rules say this surface's slide travels from
    pub fn animation_direction(self) -> Option<SlideOrigin> {
        self.animation_direction
    }

    /// how far matching rules say this surface's slide travels
    pub fn animation_distance(self) -> Option<SlideDistance> {
        self.animation_distance
    }

    /// Which capture paths redact this layer.
    pub fn block_out_from(self) -> BlockOutFrom {
        self.block_out.from
    }

    pub fn block_out(self) -> BlockOut {
        self.block_out
    }

    pub fn draws_identically(self, other: Self) -> bool {
        let visual = |appearance: Self| Self {
            block_out: BlockOut::default(),
            ..appearance
        };
        visual(self) == visual(other)
    }

    /// effective appearance inherited by this layer root's XDG popups
    pub fn popups(self) -> PopupAppearance {
        self.popups
    }
}

impl Default for LayerAppearance {
    fn default() -> Self {
        Self {
            opacity: ViewOpacity::OPAQUE,
            blur: None,
            blur_mode: None,
            blur_ignore_alpha: None,
            shadow: None,
            dim_around: DimAround::NONE,
            corner_radius: None,
            animation: None,
            animation_direction: None,
            animation_distance: None,
            block_out: BlockOut::default(),
            popups: PopupAppearance::default(),
        }
    }
}

/// transition properties one rule contributes
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct LayerAnimationPolicy {
    enabled: Option<bool>,
    direction: Option<SlideOrigin>,
    distance: Option<SlideDistance>,
}

impl LayerAnimationPolicy {
    pub(crate) const fn new(
        enabled: Option<bool>,
        direction: Option<SlideOrigin>,
        distance: Option<SlideDistance>,
    ) -> Self {
        Self {
            enabled,
            direction,
            distance,
        }
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.enabled.is_none() && self.direction.is_none() && self.distance.is_none()
    }
}

/// one validated live layer-shell appearance rule
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayerRule {
    matcher: LayerRuleMatcher,
    policy: AppearancePolicy,
    blur_ignore_alpha: Option<BlurIgnoreAlpha>,
    corner_radius: Option<CornerRadius>,
    animation: LayerAnimationPolicy,
    popup_policy: PopupAppearancePolicy,
}

impl LayerRule {
    pub(crate) fn new(
        matcher: LayerRuleMatcher,
        policy: AppearancePolicy,
        blur_ignore_alpha: Option<BlurIgnoreAlpha>,
        corner_radius: Option<CornerRadius>,
        animation: LayerAnimationPolicy,
        popup_policy: PopupAppearancePolicy,
    ) -> Self {
        Self {
            matcher,
            policy,
            blur_ignore_alpha,
            corner_radius,
            animation,
            popup_policy,
        }
    }

    /// exact predicates used by this rule
    pub fn matcher(&self) -> &LayerRuleMatcher {
        &self.matcher
    }

    /// live appearance properties contributed by this rule
    pub fn policy(&self) -> AppearancePolicy {
        self.policy
    }

    /// live popup appearance properties contributed when this rule matches
    pub fn popup_policy(&self) -> PopupAppearancePolicy {
        self.popup_policy
    }

    fn owned_bytes(&self) -> usize {
        self.matcher.owned_bytes()
    }
}

#[derive(Default)]
pub(crate) struct LayerRuleBuilder {
    rules: Vec<LayerRule>,
    owned_bytes: usize,
}

impl LayerRuleBuilder {
    pub(crate) fn push(&mut self, rule: LayerRule) -> Result<(), String> {
        if self.rules.len() == LAYER_RULE_LIMIT {
            return Err(format!("layer rule count exceeds {LAYER_RULE_LIMIT}"));
        }
        let owned_bytes = self
            .owned_bytes
            .checked_add(rule.owned_bytes())
            .ok_or_else(|| "layer rule byte count overflowed".to_owned())?;
        if owned_bytes > LAYER_RULE_AGGREGATE_BYTES {
            return Err(format!(
                "layer rules exceed the {LAYER_RULE_AGGREGATE_BYTES}-byte aggregate limit"
            ));
        }
        self.owned_bytes = owned_bytes;
        self.rules.push(rule);
        Ok(())
    }

    pub(crate) fn finish(self) -> Arc<[LayerRule]> {
        self.rules.into()
    }
}

/// resolves effective live appearance from ordered layer rules
pub fn resolve_layer_appearance(rules: &[LayerRule], identity: &LayerIdentity) -> LayerAppearance {
    let mut resolved = LayerAppearance::default();
    for rule in rules {
        if !rule.matcher.matches(identity) {
            continue;
        }
        let policy = rule.policy;
        if let Some(opacity) = policy.opacity() {
            resolved.opacity = opacity;
        }
        if let Some(blur) = policy.blur() {
            resolved.blur = Some(blur);
        }
        if let Some(mode) = policy.blur_mode() {
            resolved.blur_mode = Some(mode);
        }
        if let Some(threshold) = rule.blur_ignore_alpha {
            resolved.blur_ignore_alpha = Some(threshold);
        }
        if let Some(shadow) = policy.shadow() {
            resolved.shadow = Some(shadow);
        }
        if let Some(dim) = policy.dim_around() {
            resolved.dim_around = dim;
        }
        if let Some(radius) = rule.corner_radius {
            resolved.corner_radius = Some(radius);
        }
        if let Some(animation) = rule.animation.enabled {
            resolved.animation = Some(animation);
        }
        if let Some(direction) = rule.animation.direction {
            resolved.animation_direction = Some(direction);
        }
        if let Some(distance) = rule.animation.distance {
            resolved.animation_distance = Some(distance);
        }
        resolved.block_out = policy.block_out().apply(resolved.block_out);
        resolved.popups.overlay(rule.popup_policy);
    }
    resolved
}
