//! the typed values a monitor rule asks for

use super::{FRACTIONAL_SCALE_DENOMINATOR, MODE_DIMENSION_MAX, MonitorSelector};

/// Logical placement of a monitor in the desktop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MonitorPosition {
    Absolute((i32, i32)),
    Relative {
        anchor: MonitorSelector,
        direction: crate::Direction,
        align: MonitorAlignment,
    },
}

/// Alignment along the shared edge of two monitors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MonitorAlignment {
    #[default]
    Start,
    Center,
    End,
}

/// advertised physical mode requested for one connector
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonitorMode {
    width: u16,
    height: u16,
}

impl MonitorMode {
    /// creates a mode inside the advertised dimension bounds
    pub fn new(width: u16, height: u16) -> Option<Self> {
        let sane = |value: u16| (1..=MODE_DIMENSION_MAX).contains(&value);
        (sane(width) && sane(height)).then_some(Self { width, height })
    }

    /// physical mode width in pixels
    pub fn width(self) -> u16 {
        self.width
    }

    /// physical mode height in pixels
    pub fn height(self) -> u16 {
        self.height
    }
}

/// which advertised mode a monitor rule asks the backend to select
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MonitorModeRequest {
    #[default]
    Preferred,
    Highest,
    HighestRefresh,
    Exact(MonitorMode),
}

impl MonitorModeRequest {
    /// the size this request pins, or None when it ranks the whole mode list
    pub fn exact(self) -> Option<MonitorMode> {
        match self {
            Self::Exact(mode) => Some(mode),
            _ => None,
        }
    }
}

/// refresh rate represented exactly in millihertz
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefreshRate(i32);

impl RefreshRate {
    /// wraps a refresh the caller has already bounds-checked
    pub(super) const fn from_millihertz(millihertz: i32) -> Self {
        Self(millihertz)
    }

    /// requested refresh in millihertz
    pub fn millihertz(self) -> i32 {
        self.0
    }
}

/// output scale represented in fractional-scale protocol units of 1/120
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonitorScale(u16);

impl Default for MonitorScale {
    fn default() -> Self {
        Self(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

impl MonitorScale {
    /// creates a validated scale from fractional-scale protocol units.
    pub fn from_units(units: u16) -> Option<Self> {
        let minimum = FRACTIONAL_SCALE_DENOMINATOR / 10;
        let maximum = FRACTIONAL_SCALE_DENOMINATOR * 16;
        (minimum..=maximum).contains(&units).then_some(Self(units))
    }

    pub fn units(self) -> u16 {
        self.0
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / f64::from(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

/// which scale a monitor rule asks for
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum MonitorScaleRequest {
    Auto,
    Fixed(MonitorScale),
}

impl MonitorScaleRequest {
    /// the scale this request pins, or None when the backend derives one
    pub fn fixed(self) -> Option<MonitorScale> {
        match self {
            Self::Fixed(scale) => Some(scale),
            Self::Auto => None,
        }
    }
}

/// user-visible output transform
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MonitorTransform {
    #[default]
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl MonitorTransform {
    /// whether the transform swaps the physical width and height
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rotate90 | Self::Rotate270 | Self::Flipped90 | Self::Flipped270
        )
    }
}

/// configured variable-refresh policy for one output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AdaptiveSyncMode {
    #[default]
    Disabled,
    Always,
    OnDemand,
}

/// rGB quantization range the connector sends to the monitor
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RgbRange {
    #[default]
    Auto,
    Full,
    Limited,
}

/// cd/m² an HDR output shows SDR white at; SDR outputs ignore it
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SdrBrightness(u16);

impl SdrBrightness {
    pub const MIN: u16 = 50;
    pub const MAX: u16 = 1000;

    pub fn new(nits: u16) -> Option<Self> {
        (Self::MIN..=Self::MAX)
            .contains(&nits)
            .then_some(Self(nits))
    }

    pub fn nits(self) -> u16 {
        self.0
    }
}

impl Default for SdrBrightness {
    /// BT.2408 reference white
    fn default() -> Self {
        Self(203)
    }
}
