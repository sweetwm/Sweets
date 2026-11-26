use std::{error::Error, fmt, sync::Arc};

use crate::{CornerRadius, SpecialName};

/// maximum logical-pixel value accepted by rule geometry.
pub const WINDOW_RULE_GEOMETRY_MAX: f64 = 16_384.0;
/// longest opening close-protection interval accepted from Lua, in milliseconds.
pub const CLOSE_PROTECTION_MAX_MS: i32 = 5_000;

/// decoration mode Sweets requests for an XDG toplevel at its opening fence
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecorationPreference {
    /// retain Sweets' border-only server decoration policy
    Server,
    /// request that the application draw its own chrome
    Client,
}

impl DecorationPreference {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "server" => Some(Self::Server),
            "client" => Some(Self::Client),
            _ => None,
        }
    }

    /// stable configuration and diagnostic name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Client => "client",
        }
    }
}

/// one finite geometry value, only anchored offsets may be zero
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleLength {
    /// fraction of the target output work area in `0 < value <= 1`.
    Fraction(u64),
    /// logical pixels in `1 < value <= 16384`, or zero for an offset.
    LogicalPixels(u64),
}

impl RuleLength {
    pub(crate) fn offset(value: f64) -> Option<Self> {
        if value == 0.0 {
            Some(Self::LogicalPixels(0.0_f64.to_bits()))
        } else {
            Self::new(value)
        }
    }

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

    /// original validated numeric value.
    pub fn value(self) -> f64 {
        match self {
            Self::Fraction(bits) | Self::LogicalPixels(bits) => f64::from_bits(bits),
        }
    }

    /// whether this value is relative to the target work area.
    pub fn is_fraction(self) -> bool {
        matches!(self, Self::Fraction(_))
    }
}

/// requested floating content size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleSize {
    width: RuleLength,
    height: RuleLength,
}

impl RuleSize {
    pub(crate) fn new(width: RuleLength, height: RuleLength) -> Self {
        Self { width, height }
    }

    /// width rule.
    pub fn width(self) -> RuleLength {
        self.width
    }

    /// height rule.
    pub fn height(self) -> RuleLength {
        self.height
    }
}

/// named floating-position anchor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAnchor {
    /// center horizontally and vertically.
    Center,
    /// top-left corner.
    TopLeft,
    /// centered along the top edge.
    Top,
    /// top-right corner.
    TopRight,
    /// centered along the left edge.
    Left,
    /// centered along the right edge.
    Right,
    /// bottom-left corner.
    BottomLeft,
    /// centered along the bottom edge.
    Bottom,
    /// bottom-right corner.
    BottomRight,
}

/// requested floating position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RulePosition {
    /// place relative to a named work-area anchor.
    Anchor(WindowAnchor),
    /// work-area-relative or logical-pixel `(x, y)` coordinates.
    Coordinates(RuleLength, RuleLength),
    /// a named anchor moved inward by x and y offsets
    AnchoredOffset(WindowAnchor, RuleLength, RuleLength),
    /// center on the opening pointer when it is on the target output
    Pointer,
}

/// requested stacking class for an opening view
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowStacking {
    /// ordinary managed stacking
    Normal,
    /// persistent above class
    Above,
    /// persistent below class
    Below,
}

/// what an `xdg-activation` request does for one window
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnActivate {
    /// drop the request without focusing or marking the window urgent
    Ignore,
    /// mark the window urgent regardless of the request's seat serial
    SetUrgent,
    /// focus the window regardless of the request's seat serial
    Focus,
}

impl OnActivate {
    /// parse one configured value.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "ignore" => Some(Self::Ignore),
            "set_urgent" => Some(Self::SetUrgent),
            "focus" => Some(Self::Focus),
            _ => None,
        }
    }

    /// stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::SetUrgent => "set_urgent",
            Self::Focus => "focus",
        }
    }
}

/// how a new tiled window participates in tab groups
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowGroupRule {
    #[default]
    Never,
    Join,
    New,
}

/// optional opening properties resolved from all matching rules
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpeningPolicy {
    pub(crate) workspace: Option<u8>,
    pub(crate) monitors: Arc<[crate::MonitorSelector]>,
    pub(crate) special: Option<SpecialName>,
    pub(crate) floating: Option<bool>,
    pub(crate) group: Option<WindowGroupRule>,
    pub(crate) pinned: Option<bool>,
    pub(crate) focus: Option<bool>,
    pub(crate) focus_on_hover: Option<bool>,
    pub(crate) decorations: Option<DecorationPreference>,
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
    pub(crate) scroll_factor: Option<crate::ScrollFactor>,
    pub(crate) touchpad_scroll_factor: Option<crate::ScrollFactor>,
    pub(crate) pinch_factor: Option<crate::PinchFactor>,
    pub(crate) keep_aspect_ratio: Option<bool>,
    pub(crate) remember_geometry: Option<bool>,
    pub(crate) close_protection_ms: Option<u16>,
    pub(crate) animation: crate::WindowAnimationRule,
    pub(crate) shortcuts_inhibit: Option<bool>,
    pub(crate) maximize_requests: Option<bool>,
    pub(crate) minimize_requests: Option<bool>,
    pub(crate) fullscreen_requests: Option<bool>,
    pub(crate) stacking_requests: Option<bool>,
}

impl OpeningPolicy {
    /// requested numbered workspace
    pub fn workspace(&self) -> Option<u8> {
        self.workspace
    }

    /// requested output selectors in preference order
    pub fn monitors(&self) -> &[crate::MonitorSelector] {
        &self.monitors
    }

    /// requested named special workspace
    pub fn special(&self) -> Option<&SpecialName> {
        self.special.as_ref()
    }

    /// override the default tab-group policy for the new window
    pub fn group(&self) -> Option<WindowGroupRule> {
        self.group
    }

    /// requested floating state
    pub fn floating(&self) -> Option<bool> {
        self.floating
    }

    /// requested pinned state, which keeps a floating view on its output
    /// across every numbered workspace that output shows
    pub fn pinned(&self) -> Option<bool> {
        self.pinned
    }

    /// requested initial-focus participation
    pub fn focus(&self) -> Option<bool> {
        self.focus
    }

    /// whether pointer entry may give this window keyboard focus
    pub fn focus_on_hover(&self) -> Option<bool> {
        self.focus_on_hover
    }

    /// preferred XDG decoration mode, when a rule sets one
    pub fn decorations(&self) -> Option<DecorationPreference> {
        self.decorations
    }

    /// requested floating content size
    pub fn size(&self) -> Option<RuleSize> {
        self.size
    }

    /// smallest content size this window may be given
    pub fn min_size(&self) -> Option<RuleSize> {
        self.min_size
    }

    /// largest content size this window may be given
    pub fn max_size(&self) -> Option<RuleSize> {
        self.max_size
    }

    /// requested floating position
    pub fn position(&self) -> Option<RulePosition> {
        self.position
    }

    /// requested maximized state
    pub fn maximized(&self) -> Option<bool> {
        self.maximized
    }

    /// requested fullscreen state
    pub fn fullscreen(&self) -> Option<bool> {
        self.fullscreen
    }

    /// whether this view may activate an on-demand adaptive-sync output
    pub fn adaptive_sync(&self) -> Option<bool> {
        self.adaptive_sync
    }

    /// requested stacking class
    pub fn stacking(&self) -> Option<WindowStacking> {
        self.stacking
    }

    /// managed-window corner radius override
    pub fn corner_radius(&self) -> Option<CornerRadius> {
        self.corner_radius
    }

    /// requested `xdg-activation` outcome for this window
    pub fn on_activate(&self) -> Option<OnActivate> {
        self.on_activate
    }

    /// width of the scrolling column this window opens as
    pub fn column_width(&self) -> Option<crate::ColumnWidth> {
        self.column_width
    }

    /// scroll multiplier retained for this window and its popups
    pub fn scroll_factor(&self) -> Option<crate::ScrollFactor> {
        self.scroll_factor
    }

    /// overrides the window's regular scroll factor for native finger scrolling
    pub fn touchpad_scroll_factor(&self) -> Option<crate::ScrollFactor> {
        self.touchpad_scroll_factor
    }

    /// sensitivity retained for client pinch gestures on this window and its popups
    pub fn pinch_factor(&self) -> Option<crate::PinchFactor> {
        self.pinch_factor
    }

    /// preserve the starting ratio during an interactive floating resize
    pub fn keep_aspect_ratio(&self) -> Option<bool> {
        self.keep_aspect_ratio
    }

    /// reopen at this app's last floating rectangle on the opening output
    pub fn remember_geometry(&self) -> Option<bool> {
        self.remember_geometry
    }

    /// duration after first map during which polite close requests are refused
    pub fn close_protection_ms(&self) -> Option<u16> {
        self.close_protection_ms
    }

    /// window keeps its own whole-object animations
    pub fn animation(&self) -> Option<bool> {
        self.animation.enabled()
    }

    /// retained per-family whole window animation rule
    pub fn animation_rule(&self) -> crate::WindowAnimationRule {
        self.animation
    }

    /// window may inhibit the compositor's keyboard shortcuts
    pub fn shortcuts_inhibit(&self) -> Option<bool> {
        self.shortcuts_inhibit
    }

    /// window may ask to enter or leave maximized state
    pub fn maximize_requests(&self) -> Option<bool> {
        self.maximize_requests
    }

    /// window may ask to enter or leave minimized state
    pub fn minimize_requests(&self) -> Option<bool> {
        self.minimize_requests
    }

    /// window may ask to enter or leave fullscreen state
    pub fn fullscreen_requests(&self) -> Option<bool> {
        self.fullscreen_requests
    }

    /// X11 window may ask to go above or below other windows
    pub fn stacking_requests(&self) -> Option<bool> {
        self.stacking_requests
    }

    pub(crate) fn validated(self) -> Result<Self, RuleResolutionError> {
        self.validate()?;
        Ok(self)
    }

    pub(super) fn overlay(&mut self, later: &Self) {
        if later.workspace.is_some() {
            self.workspace = later.workspace;
            self.special = None;
        }
        if !later.monitors.is_empty() {
            self.monitors.clone_from(&later.monitors);
            self.special = None;
        }
        if later.special.is_some() {
            self.workspace = None;
            self.monitors = Arc::default();
            self.special.clone_from(&later.special);
        }
        if later.group.is_some() {
            self.group = later.group;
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
        if later.focus_on_hover.is_some() {
            self.focus_on_hover = later.focus_on_hover;
        }
        if later.decorations.is_some() {
            self.decorations = later.decorations;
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
        if later.scroll_factor.is_some() {
            self.scroll_factor = later.scroll_factor;
        }
        if later.touchpad_scroll_factor.is_some() {
            self.touchpad_scroll_factor = later.touchpad_scroll_factor;
        }
        if later.pinch_factor.is_some() {
            self.pinch_factor = later.pinch_factor;
        }
        if later.keep_aspect_ratio.is_some() {
            self.keep_aspect_ratio = later.keep_aspect_ratio;
        }
        if later.remember_geometry.is_some() {
            self.remember_geometry = later.remember_geometry;
        }
        if later.close_protection_ms.is_some() {
            self.close_protection_ms = later.close_protection_ms;
        }
        self.animation.overlay(later.animation);
        if later.shortcuts_inhibit.is_some() {
            self.shortcuts_inhibit = later.shortcuts_inhibit;
        }
        if later.maximize_requests.is_some() {
            self.maximize_requests = later.maximize_requests;
        }
        if later.minimize_requests.is_some() {
            self.minimize_requests = later.minimize_requests;
        }
        if later.fullscreen_requests.is_some() {
            self.fullscreen_requests = later.fullscreen_requests;
        }
        if later.stacking_requests.is_some() {
            self.stacking_requests = later.stacking_requests;
        }
    }

    fn validate(&self) -> Result<(), RuleResolutionError> {
        if self.workspace.is_some() && !self.monitors.is_empty() {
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

    /// the field one declaration pins against, if any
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
        if self.special.is_some() {
            return Some("special");
        }
        None
    }

    /// whether one declaration's `min_size` provably exceeds its `max_size`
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
        self.monitors
            .iter()
            .map(crate::MonitorSelector::owned_bytes)
            .sum::<usize>()
            + self.special.as_ref().map_or(0, |name| name.as_str().len())
    }
}

/// whether a minimum length is provably larger than a maximum length
fn exceeds(minimum: RuleLength, maximum: RuleLength) -> bool {
    minimum.is_fraction() == maximum.is_fraction() && minimum.value() > maximum.value()
}

/// invalid effective combination produced by one or more matching rules
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleResolutionError {
    /// workspace and monitor placement cannot both be selected
    WorkspaceMonitorConflict,
    /// floating-only geometry cannot be combined with tiled placement
    TiledGeometryConflict,
    /// a view cannot open both maximized and fullscreen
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
