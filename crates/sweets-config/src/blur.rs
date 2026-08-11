/// Global backdrop-blur policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlurConfig {
    enabled: bool,
    mode: BlurMode,
    strength: BlurStrength,
    noise: BlurNoise,
}

impl BlurConfig {
    /// Whether backdrop effects may be rendered.
    pub const fn enabled(self) -> bool {
        self.enabled
    }

    /// Default sampling mode for active effects.
    pub const fn mode(self) -> BlurMode {
        self.mode
    }

    /// Stable public blur-strength level.
    pub const fn strength(self) -> BlurStrength {
        self.strength
    }

    /// Premultiplied noise amount.
    pub const fn noise(self) -> BlurNoise {
        self.noise
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_mode(&mut self, mode: BlurMode) {
        self.mode = mode;
    }

    pub(crate) fn set_strength(&mut self, strength: BlurStrength) {
        self.strength = strength;
    }

    pub(crate) fn set_noise(&mut self, noise: BlurNoise) {
        self.noise = noise;
    }
}

impl Default for BlurConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: BlurMode::Optimized,
            strength: BlurStrength::DEFAULT,
            noise: BlurNoise::DEFAULT,
        }
    }
}

/// Backdrop source selected for an active blur effect.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlurMode {
    /// Reusable output background cache, implemented in Phase 8 Slice 5.
    #[default]
    Optimized,
    /// Exact scene pixels already rendered below this effect.
    Scene,
}

impl BlurMode {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "optimized" => Some(Self::Optimized),
            "scene" => Some(Self::Scene),
            _ => None,
        }
    }

    /// Stable configuration spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Optimized => "optimized",
            Self::Scene => "scene",
        }
    }
}

/// Validated public blur strength in the inclusive `1..=15` range.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct BlurStrength(u8);

impl BlurStrength {
    pub const MIN: u8 = 1;
    pub const MAX: u8 = 15;
    pub const DEFAULT: Self = Self(8);

    pub const fn new(value: u8) -> Option<Self> {
        if value >= Self::MIN && value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn value(self) -> u8 {
        self.0
    }
}

/// Validated finite noise amount in the inclusive `0.0..=0.25` range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurNoise(f32);

impl BlurNoise {
    pub const DEFAULT: Self = Self(0.02);

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=0.25).contains(&value)).then_some(Self(value as f32))
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

// BlurNoise contains only finite values, so its equality is reflexive.
impl Eq for BlurNoise {}
