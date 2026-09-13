use std::{error::Error, fmt};

use crate::CornerRadius;

/// Maximum logical-pixel value accepted by rule geometry.
pub const WINDOW_RULE_GEOMETRY_MAX: f64 = 16_384.0;

/// One finite positive geometry value from an opening rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleLength {
    /// Fraction of the target output work area in `0 < value <= 1`.
    Fraction(u64),
    /// Logical pixels in `1 < value <= 16384`.
    LogicalPixels(u64),
}

impl RuleLength {
    pub(crate) fn new(value: f64) -> Option<Self> {
        if !value.is_finite() || value <= 0.0 || value > WINDOW_RULE_GEOMETRY_MAX {
            return None;
        }
        if value <= 1.0 {
            Some(Self::Fraction(value.to_bits()))
        } else {
            Some(Self::LogicalPixels(value.to_bits()))
        }
    }

    /// Original validated numeric value.
    pub fn value(self) -> f64 {
        match self {
            Self::Fraction(bits) | Self::LogicalPixels(bits) => f64::from_bits(bits),
        }
    }

    /// Whether this value is relative to the target work area.
    pub fn is_fraction(self) -> bool {
        matches!(self, Self::Fraction(_))
    }
}

/// Requested floating content size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleSize {
    width: RuleLength,
    height: RuleLength,
}

impl RuleSize {
    pub(crate) fn new(width: RuleLength, height: RuleLength) -> Self {
        Self { width, height }
    }

    /// Width rule.
    pub fn width(self) -> RuleLength {
        self.width
    }

    /// Height rule.
    pub fn height(self) -> RuleLength {
        self.height
    }
}

/// Named floating-position anchor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAnchor {
    /// Center horizontally and vertically.
    Center,
    /// Top-left corner.
    TopLeft,
    /// Centered along the top edge.
    Top,
    /// Top-right corner.
    TopRight,
    /// Centered along the left edge.
    Left,
    /// Centered along the right edge.
    Right,
    /// Bottom-left corner.
    BottomLeft,
    /// Centered along the bottom edge.
    Bottom,
    /// Bottom-right corner.
    BottomRight,
}

/// Requested floating position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RulePosition {
    /// Place relative to a named work-area anchor.
    Anchor(WindowAnchor),
    /// Work-area-relative or logical-pixel `(x, y)` coordinates.
    Coordinates(RuleLength, RuleLength),
}

/// Requested stacking class for an opening view
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowStacking {
    /// Ordinary managed stacking
    Normal,
    /// Persistent above class
    Above,
    /// Persistent below class
    Below,
}

/// What an `xdg-activation` request does for one window
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnActivate {
    /// Drop the request without focusing or marking the window urgent
    Ignore,
    /// Mark the window urgent regardless of the request's seat serial
    SetUrgent,
    /// Focus the window regardless of the request's seat serial
    Focus,
}

impl OnActivate {
    /// Parse one configured value.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "ignore" => Some(Self::Ignore),
            "set_urgent" => Some(Self::SetUrgent),
            "focus" => Some(Self::Focus),
            _ => None,
        }
    }

    /// Stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::SetUrgent => "set_urgent",
            Self::Focus => "focus",
        }
    }
}

/// Optional opening properties resolved from all matching rules
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpeningPolicy {
    pub(crate) workspace: Option<u8>,
    pub(crate) monitor: Option<String>,
    pub(crate) floating: Option<bool>,
    pub(crate) pinned: Option<bool>,
    pub(crate) focus: Option<bool>,
    pub(crate) size: Option<RuleSize>,
    pub(crate) min_size: Option<RuleSize>,
    pub(crate) max_size: Option<RuleSize>,
    pub(crate) position: Option<RulePosition>,
    pub(crate) maximized: Option<bool>,
    pub(crate) fullscreen: Option<bool>,
    pub(crate) adaptive_sync: Option<bool>,
    pub(crate) stacking: Option<WindowStacking>,
    pub(crate) corner_radius: Option<CornerRadius>,
    pub(crate) on_activate: Option<OnActivate>,
    pub(crate) column_width: Option<crate::ColumnWidth>,
}

impl OpeningPolicy {
    /// Requested numbered workspace
    pub fn workspace(&self) -> Option<u8> {
        self.workspace
    }

    /// Requested output connector name
    pub fn monitor(&self) -> Option<&str> {
        self.monitor.as_deref()
    }

    /// Requested floating state
    pub fn floating(&self) -> Option<bool> {
        self.floating
    }

    /// Requested pinned state, which keeps a floating view on its output
    /// across every numbered workspace that output shows
    pub fn pinned(&self) -> Option<bool> {
        self.pinned
    }

    /// Requested initial-focus participation
    pub fn focus(&self) -> Option<bool> {
        self.focus
    }

    /// Requested floating content size
    pub fn size(&self) -> Option<RuleSize> {
        self.size
    }

    /// Smallest content size this window may be given
    pub fn min_size(&self) -> Option<RuleSize> {
        self.min_size
    }

    /// Largest content size this window may be given
    pub fn max_size(&self) -> Option<RuleSize> {
        self.max_size
    }

    /// Requested floating position
    pub fn position(&self) -> Option<RulePosition> {
        self.position
    }

    /// Requested maximized state
    pub fn maximized(&self) -> Option<bool> {
        self.maximized
    }

    /// Requested fullscreen state
    pub fn fullscreen(&self) -> Option<bool> {
        self.fullscreen
    }

    /// Whether this view may activate an on-demand adaptive-sync output
    pub fn adaptive_sync(&self) -> Option<bool> {
        self.adaptive_sync
    }

    /// Requested stacking class
    pub fn stacking(&self) -> Option<WindowStacking> {
        self.stacking
    }

    /// Managed-window corner radius override
    pub fn corner_radius(&self) -> Option<CornerRadius> {
        self.corner_radius
    }

    /// Requested `xdg-activation` outcome for this window
    pub fn on_activate(&self) -> Option<OnActivate> {
        self.on_activate
    }

    /// width of the scrolling column this window opens as
    pub fn column_width(&self) -> Option<crate::ColumnWidth> {
        self.column_width
    }

    pub(crate) fn validated(self) -> Result<Self, RuleResolutionError> {
        self.validate()?;
        Ok(self)
    }

    pub(super) fn overlay(&mut self, later: &Self) {
        if later.workspace.is_some() {
            self.workspace = later.workspace;
        }
        if later.monitor.is_some() {
            self.monitor.clone_from(&later.monitor);
        }
        if later.floating.is_some() {
            self.floating = later.floating;
        }
        if later.pinned.is_some() {
            self.pinned = later.pinned;
        }
        if later.focus.is_some() {
            self.focus = later.focus;
        }
        if later.size.is_some() {
            self.size = later.size;
        }
        if later.min_size.is_some() {
            self.min_size = later.min_size;
        }
        if later.max_size.is_some() {
            self.max_size = later.max_size;
        }
        if later.position.is_some() {
            self.position = later.position;
        }
        if later.maximized.is_some() {
            self.maximized = later.maximized;
        }
        if later.fullscreen.is_some() {
            self.fullscreen = later.fullscreen;
        }
        if later.adaptive_sync.is_some() {
            self.adaptive_sync = later.adaptive_sync;
        }
        if later.stacking.is_some() {
            self.stacking = later.stacking;
        }
        if later.corner_radius.is_some() {
            self.corner_radius = later.corner_radius;
        }
        if later.on_activate.is_some() {
            self.on_activate = later.on_activate;
        }
        if later.column_width.is_some() {
            self.column_width = later.column_width;
        }
    }

    fn validate(&self) -> Result<(), RuleResolutionError> {
        if self.workspace.is_some() && self.monitor.is_some() {
            return Err(RuleResolutionError::WorkspaceMonitorConflict);
        }
        if self.floating == Some(false) && (self.size.is_some() || self.position.is_some()) {
            return Err(RuleResolutionError::TiledGeometryConflict);
        }
        if self.maximized == Some(true) && self.fullscreen == Some(true) {
            return Err(RuleResolutionError::MaximizedFullscreenConflict);
        }
        Ok(())
    }

    /// The field one declaration pins against, if any
    pub(crate) fn pinned_conflict(&self) -> Option<&'static str> {
        if self.pinned != Some(true) {
            return None;
        }
        if self.floating == Some(false) {
            return Some("floating = false");
        }
        if self.maximized == Some(true) {
            return Some("maximized");
        }
        if self.fullscreen == Some(true) {
            return Some("fullscreen");
        }
        None
    }

    /// Whether one declaration's `min_size` provably exceeds its `max_size`
    pub(crate) fn size_bounds_conflict(&self) -> bool {
        self.min_size.zip(self.max_size).is_some_and(|(min, max)| {
            exceeds(min.width(), max.width()) || exceeds(min.height(), max.height())
        })
    }

    pub(super) fn finish(mut self) -> Result<Self, RuleResolutionError> {
        self.validate()?;
        if self.floating.is_none()
            && (self.size.is_some() || self.position.is_some() || self.pinned == Some(true))
        {
            self.floating = Some(true);
        }
        Ok(self)
    }

    pub(super) fn owned_bytes(&self) -> usize {
        self.monitor.as_ref().map_or(0, String::len)
    }
}

/// Whether a minimum length is provably larger than a maximum length
fn exceeds(minimum: RuleLength, maximum: RuleLength) -> bool {
    minimum.is_fraction() == maximum.is_fraction() && minimum.value() > maximum.value()
}

/// Invalid effective combination produced by one or more matching rules
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleResolutionError {
    /// Workspace and monitor placement cannot both be selected
    WorkspaceMonitorConflict,
    /// Floating-only geometry cannot be combined with tiled placement
    TiledGeometryConflict,
    /// A view cannot open both maximized and fullscreen
    MaximizedFullscreenConflict,
}

impl fmt::Display for RuleResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::WorkspaceMonitorConflict => {
                "effective window rule selects both workspace and monitor"
            }
            Self::TiledGeometryConflict => {
                "effective window rule combines floating geometry with floating = false"
            }
            Self::MaximizedFullscreenConflict => {
                "effective window rule enables both maximized and fullscreen"
            }
        };
        formatter.write_str(message)
    }
}

impl Error for RuleResolutionError {}
