pub(crate) mod lua;

/// global backdrop blur policy
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlurConfig {
    enabled: bool,
    mode: BlurMode,
    strength: BlurStrength,
    finish: BlurFinish,
}

impl BlurConfig {
    /// copies this policy with a runtime master switch
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// backdrop effects rendered
    pub const fn enabled(self) -> bool {
        self.enabled
    }

    /// default sampling mode for active effects
    pub const fn mode(self) -> BlurMode {
        self.mode
    }

    /// stable public blur strength level
    pub const fn strength(self) -> BlurStrength {
        self.strength
    }

    /// noise and colour applied to the blurred result
    pub const fn finish(self) -> BlurFinish {
        self.finish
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

    pub(crate) fn finish_mut(&mut self) -> &mut BlurFinish {
        &mut self.finish
    }
}

impl Default for BlurConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: BlurMode::Optimized,
            strength: BlurStrength::DEFAULT,
            finish: BlurFinish::DEFAULT,
        }
    }
}

/// backdrop source selected for an active blur effect
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlurMode {
    /// reusable output background cache
    #[default]
    Optimized,
    /// exact scene pixels already rendered below this effect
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

    /// stable configuration spelling
    pub const fn name(self) -> &'static str {
        match self {
            Self::Optimized => "optimized",
            Self::Scene => "scene",
        }
    }
}

/// validated public blur strength in the inclusive `1..=15` range.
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

/// validated finite noise amount in the inclusive `0.0..=0.25` range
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

// blurNoise contains only finite values, so its equality is reflexive
impl Eq for BlurNoise {}

/// what the last blur pass does to the blurred colour. The optimized cache is
/// taken before this pass, so changing it never rebuilds that cache
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurFinish {
    noise: BlurNoise,
    saturation: f32,
    brightness: f32,
    contrast: f32,
}

impl BlurFinish {
    pub const DEFAULT: Self = Self {
        noise: BlurNoise::DEFAULT,
        saturation: 1.0,
        brightness: 1.0,
        contrast: 1.0,
    };
    pub const SATURATION_MAX: f64 = 4.0;
    pub const BRIGHTNESS_MAX: f64 = 2.0;
    pub const CONTRAST_MAX: f64 = 2.0;

    pub const fn noise(self) -> BlurNoise {
        self.noise
    }

    /// 0.0 is greyscale and 1.0 leaves colour unchanged
    pub const fn saturation(self) -> f32 {
        self.saturation
    }

    /// multiplier on the blurred colour
    pub const fn brightness(self) -> f32 {
        self.brightness
    }

    /// 0.0 is flat mid-grey and 1.0 leaves contrast unchanged
    pub const fn contrast(self) -> f32 {
        self.contrast
    }

    /// whether the colour transform is the identity
    pub fn is_neutral_color(self) -> bool {
        self.saturation == 1.0 && self.brightness == 1.0 && self.contrast == 1.0
    }

    pub(crate) fn set_noise(&mut self, noise: BlurNoise) {
        self.noise = noise;
    }

    pub(crate) fn set_saturation(&mut self, value: f64) -> Option<()> {
        self.saturation = bounded_factor(value, Self::SATURATION_MAX)?;
        Some(())
    }

    pub(crate) fn set_brightness(&mut self, value: f64) -> Option<()> {
        self.brightness = bounded_factor(value, Self::BRIGHTNESS_MAX)?;
        Some(())
    }

    pub(crate) fn set_contrast(&mut self, value: f64) -> Option<()> {
        self.contrast = bounded_factor(value, Self::CONTRAST_MAX)?;
        Some(())
    }
}

impl Default for BlurFinish {
    fn default() -> Self {
        Self::DEFAULT
    }
}

// every field is finite, so equality is reflexive
impl Eq for BlurFinish {}

fn bounded_factor(value: f64, max: f64) -> Option<f32> {
    (value.is_finite() && (0.0..=max).contains(&value)).then_some(value as f32)
}
