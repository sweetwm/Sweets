/// pointer acceleration speed validated to libinput's normalized range
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccelSpeed(u64);

impl AccelSpeed {
    /// smallest accepted acceleration speed
    pub const MIN: f64 = -1.0;
    /// largest accepted acceleration speed
    pub const MAX: f64 = 1.0;

    pub(crate) fn new(value: f64) -> Option<Self> {
        if !value.is_finite() || !(Self::MIN..=Self::MAX).contains(&value) {
            return None;
        }
        let value = if value == 0.0 { 0.0 } else { value };
        Some(Self(value.to_bits()))
    }

    /// returns the normalized libinput acceleration speed
    pub fn as_f64(self) -> f64 {
        f64::from_bits(self.0)
    }
}

/// whether a device delivers input, and libinput's third mode that answers
/// the question only while an external mouse is plugged in
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputEnabled {
    Enabled,
    Disabled,
    DisabledOnExternalMouse,
}

impl From<bool> for InputEnabled {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

impl InputEnabled {
    /// whether this mode can deliver input at all, only libinput knows
    /// whether an external mouse is currently silencing the third one
    pub fn delivers(self) -> bool {
        !matches!(self, Self::Disabled)
    }

    /// name this mode is configured and logged with
    pub fn name(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::DisabledOnExternalMouse => "disabled_on_external_mouse",
        }
    }
}

/// multiplier Sweets applies to one axis of the scroll distance a device
/// reports
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScrollAxisFactor(u64);

impl ScrollAxisFactor {
    /// smallest accepted factor; zero would silently turn scrolling off
    pub const MIN: f64 = 0.01;
    /// largest accepted factor
    pub const MAX: f64 = 10.0;
    /// an axis whose scrolling is left unchanged
    pub const DEFAULT: Self = Self(1.0f64.to_bits());

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (Self::MIN..=Self::MAX).contains(&value))
            .then(|| Self(value.to_bits()))
    }

    pub fn as_f64(self) -> f64 {
        f64::from_bits(self.0)
    }

    pub fn is_default(self) -> bool {
        self == Self::DEFAULT
    }
}

/// scroll multipliers for one device, one per axis
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScrollFactor {
    horizontal: ScrollAxisFactor,
    vertical: ScrollAxisFactor,
}

impl ScrollFactor {
    /// a device whose scrolling is left unchanged on both axes
    pub const DEFAULT: Self = Self {
        horizontal: ScrollAxisFactor::DEFAULT,
        vertical: ScrollAxisFactor::DEFAULT,
    };

    /// one factor for both axes, which is what a bare number means
    pub fn uniform(factor: ScrollAxisFactor) -> Self {
        Self {
            horizontal: factor,
            vertical: factor,
        }
    }

    pub fn horizontal(self) -> ScrollAxisFactor {
        self.horizontal
    }

    pub fn vertical(self) -> ScrollAxisFactor {
        self.vertical
    }

    pub(crate) fn set_horizontal(&mut self, factor: ScrollAxisFactor) {
        self.horizontal = factor;
    }

    pub(crate) fn set_vertical(&mut self, factor: ScrollAxisFactor) {
        self.vertical = factor;
    }

    pub fn is_default(self) -> bool {
        self == Self::DEFAULT
    }
}

/// libinput pointer acceleration profile
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccelProfile {
    Adaptive,
    Flat,
    Custom,
}

/// when a device turns motion into scrolling
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollMethod {
    None,
    TwoFinger,
    Edge,
    OnButtonDown,
}

impl ScrollMethod {
    pub(crate) const NAMES: [(&str, Self); 4] = [
        ("none", Self::None),
        ("two_finger", Self::TwoFinger),
        ("edge", Self::Edge),
        ("on_button_down", Self::OnButtonDown),
    ];

    /// whether only a touchpad can produce this method
    pub(crate) fn needs_touchpad(self) -> bool {
        matches!(self, Self::TwoFinger | Self::Edge)
    }
}

/// how a clickpad decides which button a physical click is
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClickMethod {
    ButtonAreas,
    Clickfinger,
}

impl ClickMethod {
    pub(crate) const NAMES: [(&str, Self); 2] = [
        ("button_areas", Self::ButtonAreas),
        ("clickfinger", Self::Clickfinger),
    ];
}

/// buttons produced by a one, two and three finger tap
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TapButtonMap {
    LeftRightMiddle,
    LeftMiddleRight,
}

impl TapButtonMap {
    pub(crate) const NAMES: [(&str, Self); 2] = [
        ("lrm", Self::LeftRightMiddle),
        ("lmr", Self::LeftMiddleRight),
    ];
}

/// evdev code of the button that on_button_down scrolling holds
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScrollButton(u32);

impl ScrollButton {
    pub(crate) fn new(code: u32) -> Self {
        Self(code)
    }

    pub fn code(self) -> u32 {
        self.0
    }
}
