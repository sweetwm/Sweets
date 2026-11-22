pub(crate) mod lua;

use crate::BorderPaint;

/// global drop-shadow policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShadowConfig {
    enabled: bool,
    floating_only: bool,
    range: ShadowRange,
    offset: ShadowOffset,
    power: ShadowPower,
    scale: ShadowScale,
    sharp: bool,
    color: BorderPaint,
    /// the paint used while another view holds focus, absent when no
    /// configuration layer named one so that `color` answers both states
    color_inactive: Option<BorderPaint>,
}

impl ShadowConfig {
    /// copies this policy with a runtime master switch
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// whether shadows may be drawn at all
    pub const fn enabled(self) -> bool {
        self.enabled
    }

    /// whether only floating views cast a shadow
    pub const fn floating_only(self) -> bool {
        self.floating_only
    }

    /// how far the falloff reaches beyond the window's outer rectangle
    pub const fn range(self) -> ShadowRange {
        self.range
    }

    /// where the shadow's shape sits relative to that rectangle
    pub const fn offset(self) -> ShadowOffset {
        self.offset
    }

    /// the exponent the falloff is raised to
    pub const fn power(self) -> ShadowPower {
        self.power
    }

    /// how far the shape is grown or shrunk about its own centre
    pub const fn scale(self) -> ShadowScale {
        self.scale
    }

    /// whether the falloff is replaced by a hard edge
    pub const fn sharp(self) -> bool {
        self.sharp
    }

    /// the paint drawn while this view holds focus
    pub const fn color(self) -> BorderPaint {
        self.color
    }

    /// the paint drawn while another view holds focus
    pub fn color_inactive(self) -> BorderPaint {
        self.color_inactive.unwrap_or(self.color)
    }

    /// the configured inactive paint before falling back to the active colour
    pub const fn inactive_color_override(self) -> Option<BorderPaint> {
        self.color_inactive
    }

    /// the paint for one focus state, which is the whole of what the focus
    /// change this policy rides has to resolve
    pub fn paint_for(self, focused: bool) -> BorderPaint {
        if focused {
            self.color
        } else {
            self.color_inactive()
        }
    }

    /// whether this policy can put a pixel on screen at all
    pub fn draws_nothing(self) -> bool {
        !self.enabled || (self.range.value() == 0 && self.offset.is_zero())
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_floating_only(&mut self, floating_only: bool) {
        self.floating_only = floating_only;
    }

    pub(crate) fn set_range(&mut self, range: ShadowRange) {
        self.range = range;
    }

    pub(crate) fn set_offset(&mut self, offset: ShadowOffset) {
        self.offset = offset;
    }

    pub(crate) fn set_power(&mut self, power: ShadowPower) {
        self.power = power;
    }

    pub(crate) fn set_scale(&mut self, scale: ShadowScale) {
        self.scale = scale;
    }

    pub(crate) fn set_sharp(&mut self, sharp: bool) {
        self.sharp = sharp;
    }

    pub(crate) fn set_color(&mut self, color: BorderPaint) {
        self.color = color;
    }

    pub(crate) fn set_color_inactive(&mut self, color: BorderPaint) {
        self.color_inactive = Some(color);
    }
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            floating_only: false,
            range: ShadowRange::DEFAULT,
            offset: ShadowOffset::ZERO,
            power: ShadowPower::DEFAULT,
            scale: ShadowScale::DEFAULT,
            sharp: false,
            color: BorderPaint::solid(crate::Rgba::new(0, 0, 0, 0xb0)),
            color_inactive: None,
        }
    }
}

/// validated falloff reach in logical pixels, in the inclusive `0..=100` range
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ShadowRange(u16);

impl ShadowRange {
    pub const MAX: u16 = 100;
    pub const DEFAULT: Self = Self(0);

    pub const fn new(value: u16) -> Option<Self> {
        if value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn value(self) -> u16 {
        self.0
    }
}

/// validated shadow displacement in logical pixels, bounded on each axis
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ShadowOffset {
    x: i32,
    y: i32,
}

impl ShadowOffset {
    /// largest accepted displacement on either axis, in logical pixels
    pub const LIMIT: i32 = 512;
    /// no displacement at all
    pub const ZERO: Self = Self { x: 0, y: 0 };

    pub const fn new(x: i32, y: i32) -> Option<Self> {
        if x.abs() <= Self::LIMIT && y.abs() <= Self::LIMIT {
            Some(Self { x, y })
        } else {
            None
        }
    }

    /// horizontal displacement, positive to the right
    pub const fn x(self) -> i32 {
        self.x
    }

    /// vertical displacement, positive downward
    pub const fn y(self) -> i32 {
        self.y
    }

    /// whether this displacement moves the shape at all
    pub const fn is_zero(self) -> bool {
        self.x == 0 && self.y == 0
    }
}

/// validated falloff exponent in the inclusive `1..=4` range
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ShadowPower(u8);

impl ShadowPower {
    pub const MIN: u8 = 1;
    pub const MAX: u8 = 4;
    pub const DEFAULT: Self = Self(3);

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

/// validated finite shape scale in the inclusive `0.05..=2.0` range
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowScale(f32);

impl ShadowScale {
    pub const MIN: f64 = 0.05;
    pub const MAX: f64 = 2.0;
    pub const DEFAULT: Self = Self(1.0);

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (Self::MIN..=Self::MAX).contains(&value))
            .then_some(Self(value as f32))
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

// shadowScale contains only finite values, so its equality is reflexive
impl Eq for ShadowScale {}

#[cfg(test)]
mod tests {
    use super::{ShadowConfig, ShadowOffset, ShadowPower, ShadowRange, ShadowScale};

    #[test]
    fn bounds_reject_values_outside_the_documented_ranges() {
        assert!(ShadowRange::new(ShadowRange::MAX).is_some());
        assert!(ShadowRange::new(ShadowRange::MAX + 1).is_none());
        assert!(ShadowPower::new(0).is_none());
        assert!(ShadowPower::new(ShadowPower::MAX + 1).is_none());
        assert!(ShadowScale::new(0.0).is_none());
        assert!(ShadowScale::new(f64::NAN).is_none());
        assert!(ShadowScale::new(ShadowScale::MAX).is_some());
        assert!(ShadowOffset::new(ShadowOffset::LIMIT, -ShadowOffset::LIMIT).is_some());
        assert!(ShadowOffset::new(ShadowOffset::LIMIT + 1, 0).is_none());
    }

    #[test]
    fn an_unset_inactive_colour_falls_back_to_the_active_one() {
        let mut config = ShadowConfig::default();
        assert_eq!(config.color_inactive(), config.color());
        assert_eq!(config.paint_for(false), config.paint_for(true));

        let inactive = crate::BorderPaint::solid(crate::Rgba::new(0, 0, 0, 0x40));
        config.set_color_inactive(inactive);
        assert_eq!(config.paint_for(false), inactive);
        assert_eq!(config.paint_for(true), config.color());
    }

    #[test]
    fn a_policy_with_no_reach_and_no_offset_draws_nothing() {
        let mut config = ShadowConfig::default();
        assert!(config.draws_nothing());
        config.set_enabled(true);
        assert!(config.draws_nothing());
        config.set_range(ShadowRange::new(8).expect("in range"));
        assert!(!config.draws_nothing());

        let mut offset_only = ShadowConfig::default();
        offset_only.set_enabled(true);
        offset_only.set_offset(ShadowOffset::new(0, 6).expect("in range"));
        assert!(!offset_only.draws_nothing());
    }
}
