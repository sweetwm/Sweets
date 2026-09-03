pub(crate) mod lua;

use crate::{BlurMode, CornerRadius, ViewIdentity, WindowConfig, WindowRule};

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

    /// Clamps a computed renderer multiplier into the validated range
    pub fn clamped(value: f32) -> Self {
        Self::new(f64::from(value.clamp(0.0, 1.0))).unwrap_or(Self::OPAQUE)
    }
}

// ViewOpacity can contain only finite values, so its equality is reflexive.
impl Eq for ViewOpacity {}

impl Default for ViewOpacity {
    fn default() -> Self {
        Self::OPAQUE
    }
}

/// Effective compositor appearance for XDG popups owned by one matched root.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PopupAppearance {
    opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    corner_radius: Option<CornerRadius>,
}

impl PopupAppearance {
    /// Whole-popup surface-tree opacity, independent from the owning root.
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// Optional compositor force or veto selected for XDG popups.
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional popup-specific blur mode override.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional corner radius used to clip popup backdrop effects.
    pub fn corner_radius(self) -> Option<CornerRadius> {
        self.corner_radius
    }

    pub(crate) fn overlay(&mut self, policy: PopupAppearancePolicy) {
        if let Some(opacity) = policy.opacity {
            self.opacity = opacity;
        }
        if let Some(blur) = policy.blur {
            self.blur = Some(blur);
        }
        if let Some(mode) = policy.blur_mode {
            self.blur_mode = Some(mode);
        }
        if let Some(radius) = policy.corner_radius {
            self.corner_radius = Some(radius);
        }
    }
}

/// Properties contributed by one matching popup appearance rule block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PopupAppearancePolicy {
    opacity: Option<ViewOpacity>,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    corner_radius: Option<CornerRadius>,
}

impl PopupAppearancePolicy {
    pub(crate) fn new(
        opacity: Option<ViewOpacity>,
        blur: Option<bool>,
        blur_mode: Option<BlurMode>,
        corner_radius: Option<CornerRadius>,
    ) -> Self {
        Self {
            opacity,
            blur,
            blur_mode,
            corner_radius,
        }
    }

    /// Optional whole-popup opacity contributed by this rule.
    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    /// Optional popup blur force or veto contributed by this rule.
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional popup blur mode contributed by this rule.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional popup backdrop-effect corner radius contributed by this rule.
    pub fn corner_radius(self) -> Option<CornerRadius> {
        self.corner_radius
    }

    pub(crate) fn is_empty(self) -> bool {
        self.opacity.is_none()
            && self.blur.is_none()
            && self.blur_mode.is_none()
            && self.corner_radius.is_none()
    }
}

/// Effective live compositor appearance for one managed view.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ViewAppearance {
    opacity: ViewOpacity,
    unfocused_opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    popups: PopupAppearance,
}

impl ViewAppearance {
    /// Whole-content opacity applied to the managed root surface tree while
    /// the view holds focus
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// Whole-content opacity applied while another view holds focus
    pub fn unfocused_opacity(self) -> ViewOpacity {
        self.unfocused_opacity
    }

    /// The opacity this view is drawn with in one focus state
    pub fn opacity_for(self, focused: bool) -> ViewOpacity {
        if focused {
            self.opacity
        } else {
            self.unfocused_opacity
        }
    }

    /// Optional compositor force/veto selected by matching rules.
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view mode override.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Effective appearance inherited by this view's XDG popups.
    pub fn popups(self) -> PopupAppearance {
        self.popups
    }
}

/// Properties contributed by one matching live appearance rule.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppearancePolicy {
    opacity: Option<ViewOpacity>,
    unfocused_opacity: Option<ViewOpacity>,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
}

impl AppearancePolicy {
    pub(crate) fn new(
        opacity: Option<ViewOpacity>,
        unfocused_opacity: Option<ViewOpacity>,
        blur: Option<bool>,
        blur_mode: Option<BlurMode>,
    ) -> Self {
        Self {
            opacity,
            unfocused_opacity,
            blur,
            blur_mode,
        }
    }

    /// Optional focused whole-content opacity contributed by this rule
    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    /// Optional unfocused whole-content opacity contributed by this rule
    pub fn unfocused_opacity(self) -> Option<ViewOpacity> {
        self.unfocused_opacity
    }

    /// Optional compositor force/veto contributed by this rule
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view blur mode contributed by this rule.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    pub(crate) fn is_empty(self) -> bool {
        self.opacity.is_none()
            && self.unfocused_opacity.is_none()
            && self.blur.is_none()
            && self.blur_mode.is_none()
    }
}

/// Resolves effective appearance from ordered validated rules.
pub fn resolve_view_appearance(
    window: WindowConfig,
    rules: &[WindowRule],
    identity: &ViewIdentity,
) -> ViewAppearance {
    let mut resolved = ViewAppearance {
        opacity: window.opacity(),
        unfocused_opacity: window.unfocused_opacity(),
        ..ViewAppearance::default()
    };
    for rule in rules {
        if rule.matcher.matches(identity) {
            let policy = rule.appearance_policy;
            if let Some(opacity) = policy.opacity {
                resolved.opacity = opacity;
            }
            if let Some(opacity) = policy.unfocused_opacity {
                resolved.unfocused_opacity = opacity;
            }
            if let Some(blur) = policy.blur {
                resolved.blur = Some(blur);
            }
            if let Some(mode) = policy.blur_mode {
                resolved.blur_mode = Some(mode);
            }
            resolved.popups.overlay(rule.popup_policy);
        }
    }
    resolved
}
