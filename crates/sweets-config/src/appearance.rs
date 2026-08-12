use crate::{BlurMode, ViewIdentity, WindowRule};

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

    pub(crate) fn is_empty(self) -> bool {
        self.opacity.is_none() && self.blur.is_none() && self.blur_mode.is_none()
    }
}

/// Resolves effective appearance from ordered validated rules.
pub fn resolve_view_appearance(rules: &[WindowRule], identity: &ViewIdentity) -> ViewAppearance {
    let mut resolved = ViewAppearance::default();
    for rule in rules {
        if rule.matcher.matches(identity) {
            let policy = rule.appearance_policy;
            if let Some(opacity) = policy.opacity {
                resolved.opacity = opacity;
            }
            if let Some(blur) = policy.blur {
                resolved.blur = Some(blur);
            }
            if let Some(mode) = policy.blur_mode {
                resolved.blur_mode = Some(mode);
            }
        }
    }
    resolved
}
