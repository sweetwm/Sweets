/// sensitivity exponent for cumulative client pinch scale
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinchFactor(u64);

impl PinchFactor {
    pub const MIN: f64 = 0.01;
    pub const MAX: f64 = 10.0;
    pub const DEFAULT: Self = Self(1.0f64.to_bits());

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (Self::MIN..=Self::MAX).contains(&value))
            .then(|| Self(value.to_bits()))
    }

    pub fn as_f64(self) -> f64 {
        f64::from_bits(self.0)
    }
}
