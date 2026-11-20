pub(crate) mod lua;

use crate::{BlurMode, BorderOverride, CornerRadius, Rgba, ViewIdentity, WindowConfig, WindowRule};

/// finite whole content opacity selected by Sweets policy
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewOpacity(f32);

impl ViewOpacity {
    /// fully transparent content
    pub const TRANSPARENT: Self = Self(0.0);
    /// fully opaque compositor policy
    pub const OPAQUE: Self = Self(1.0);

    /// validates a finite value in the inclusive `0.0..=1.0` range
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(Self(value as f32))
    }

    /// renderer multiplier
    pub fn value(self) -> f32 {
        self.0
    }

    /// clamps computed renderer multiplier into the validated range
    pub fn clamped(value: f32) -> Self {
        Self::new(f64::from(value.clamp(0.0, 1.0))).unwrap_or(Self::OPAQUE)
    }
}

// viewOpacity can contain only finite values, so its equality is reflexive
impl Eq for ViewOpacity {}

impl Default for ViewOpacity {
    fn default() -> Self {
        Self::OPAQUE
    }
}

/// the colour drawn over an unfocused window's own content
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewDim {
    color: Option<Rgba>,
    alpha: f32,
}

impl ViewDim {
    /// no darkening at all, which is also what a focused window resolves
    pub const NONE: Self = Self {
        color: None,
        alpha: 0.0,
    };

    /// validates the legacy black-dim strength in the inclusive `0.0..=1.0`
    /// range
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(Self {
            color: None,
            alpha: value as f32,
        })
    }

    /// creates a coloured dim; a transparent colour draws nothing
    pub const fn from_color(color: Rgba) -> Self {
        Self {
            color: Some(color),
            alpha: color.channels()[3] as f32 / 255.0,
        }
    }

    /// configured colour, absent for the legacy numeric black form
    pub const fn color(self) -> Option<Rgba> {
        self.color
    }

    /// overlay alpha, retaining the full precision of the numeric form
    pub const fn alpha(self) -> f32 {
        self.alpha
    }

    /// dim draws nothing, so the render path emits no term at all
    /// rather than compositing a fully transparent one every frame
    pub fn is_none(self) -> bool {
        self.alpha <= 0.0
    }
}

// ViewDim can contain only validated finite alpha values, so its equality is
// reflexive.
impl Eq for ViewDim {}

impl Default for ViewDim {
    fn default() -> Self {
        Self::NONE
    }
}

/// the colour one owner darkens the rest of its output with, absent drawing
/// nothing
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DimAround(Option<Rgba>);

impl DimAround {
    /// no dimmer, which is also how a later rule clears an earlier one
    pub const NONE: Self = Self(None);

    pub const fn new(color: Rgba) -> Self {
        Self(Some(color))
    }

    /// the colour to draw, absent when it would draw nothing
    pub fn color(self) -> Option<Rgba> {
        self.0.filter(|color| color.channels()[3] > 0)
    }
}

/// the live facts one view's `dim_inactive` resolves through
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DimState {
    focused: bool,
    fullscreen: bool,
}

impl DimState {
    /// the state resolved from the two facts that decide it
    pub const fn new(focused: bool, fullscreen: bool) -> Self {
        Self {
            focused,
            fullscreen,
        }
    }
}

/// opacity values one opacity field contributes, each absent unless the
/// field named it
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpacityStates {
    pub focused: Option<ViewOpacity>,
    pub unfocused: Option<ViewOpacity>,
    pub dragged: Option<ViewOpacity>,
    pub fullscreen: Option<ViewOpacity>,
}

impl OpacityStates {
    /// this field named no state at all
    pub const fn is_empty(self) -> bool {
        self.focused.is_none()
            && self.unfocused.is_none()
            && self.dragged.is_none()
            && self.fullscreen.is_none()
    }
}

/// focus, drag and covering fullscreen facts used to resolve opacity
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpacityState {
    focused: bool,
    dragged: bool,
    fullscreen: bool,
}

impl OpacityState {
    pub const FOCUSED: Self = Self {
        focused: true,
        dragged: false,
        fullscreen: false,
    };
    pub const UNFOCUSED: Self = Self {
        focused: false,
        dragged: false,
        fullscreen: false,
    };

    pub const fn new(focused: bool, dragged: bool, fullscreen: bool) -> Self {
        Self {
            focused,
            dragged,
            fullscreen,
        }
    }

    pub const fn focused(self) -> bool {
        self.focused
    }

    pub const fn fullscreen(self) -> bool {
        self.fullscreen
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlockOutFrom {
    #[default]
    None,
    Screencast,
    ScreenCapture,
}

impl BlockOutFrom {
    /// parses one configured value
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "screencast" => Some(Self::Screencast),
            "screen_capture" => Some(Self::ScreenCapture),
            _ => None,
        }
    }

    /// stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Screencast => "screencast",
            Self::ScreenCapture => "screen_capture",
        }
    }

    pub fn blocks(self, capture: CaptureKind) -> bool {
        match self {
            Self::None => false,
            Self::Screencast => capture == CaptureKind::Stream,
            Self::ScreenCapture => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlockOutStyle {
    #[default]
    Black,
    Hide,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BlockOut {
    pub from: BlockOutFrom,
    pub style: BlockOutStyle,
}

impl BlockOut {
    pub(crate) fn same_capture(self, other: Self) -> bool {
        self.from == other.from && (self.from == BlockOutFrom::None || self.style == other.style)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct BlockOutOverride {
    pub(crate) from: Option<BlockOutFrom>,
    pub(crate) style: Option<BlockOutStyle>,
}

impl BlockOutOverride {
    pub(crate) fn apply(self, base: BlockOut) -> BlockOut {
        BlockOut {
            from: self.from.unwrap_or(base.from),
            style: self.style.unwrap_or(base.style),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureKind {
    Stream,
    OneShot,
}

/// when one window's rule holds the session's idle timers off
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IdleInhibitMode {
    #[default]
    None,
    Always,
    Focus,
    Fullscreen,
}

impl IdleInhibitMode {
    /// parses one configured value
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "always" => Some(Self::Always),
            "focus" => Some(Self::Focus),
            "fullscreen" => Some(Self::Fullscreen),
            _ => None,
        }
    }

    /// stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Always => "always",
            Self::Focus => "focus",
            Self::Fullscreen => "fullscreen",
        }
    }

    /// this mode holds inhibition for a view in one live state
    pub fn satisfied(self, state: IdleInhibitState) -> bool {
        // every mode requires the view to be drawn, which is the same
        // visibility question a client inhibitor already passes
        state.visible
            && match self {
                Self::None => false,
                Self::Always => true,
                Self::Focus => state.focused,
                Self::Fullscreen => state.fullscreen,
            }
    }
}

/// the live facts one view's `idle_inhibit` mode resolves through
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IdleInhibitState {
    visible: bool,
    focused: bool,
    fullscreen: bool,
}

impl IdleInhibitState {
    /// the state resolved from the three facts that decide it
    pub const fn new(visible: bool, focused: bool, fullscreen: bool) -> Self {
        Self {
            visible,
            focused,
            fullscreen,
        }
    }
}

/// effective compositor appearance for XDG popups owned by one matched root
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PopupAppearance {
    opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    corner_radius: Option<CornerRadius>,
}

impl PopupAppearance {
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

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

    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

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

/// effective live compositor appearance for one managed view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ViewAppearance {
    opacity: ViewOpacity,
    unfocused_opacity: ViewOpacity,
    dragged_opacity: Option<ViewOpacity>,
    fullscreen_opacity: Option<ViewOpacity>,
    dim_inactive: ViewDim,
    dim_around: DimAround,
    border: BorderOverride,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    shadow: Option<bool>,
    idle_inhibit: IdleInhibitMode,
    render_unfocused: bool,
    block_out: BlockOut,
    popups: PopupAppearance,
}

impl ViewAppearance {
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    pub fn unfocused_opacity(self) -> ViewOpacity {
        self.unfocused_opacity
    }

    pub fn dragged_opacity(self) -> Option<ViewOpacity> {
        self.dragged_opacity
    }

    /// optional opacity for covering fullscreen windows
    pub fn fullscreen_opacity(self) -> Option<ViewOpacity> {
        self.fullscreen_opacity
    }

    /// opacity for one state, with covering fullscreen taking precedence
    pub fn opacity_for(self, state: OpacityState) -> ViewOpacity {
        if state.fullscreen
            && let Some(opacity) = self.fullscreen_opacity
        {
            return opacity;
        }
        let focus_state = if state.focused {
            self.opacity
        } else {
            self.unfocused_opacity
        };
        if state.dragged {
            self.dragged_opacity.unwrap_or(focus_state)
        } else {
            focus_state
        }
    }

    /// configured darkening applied while another view holds focus
    pub fn dim_inactive(self) -> ViewDim {
        self.dim_inactive
    }

    pub fn dim_for(self, state: DimState) -> ViewDim {
        if state.focused || state.fullscreen {
            return ViewDim::NONE;
        }
        self.dim_inactive
    }

    /// the dimmer this view's rules draw behind it while it floats
    pub fn dim_around(self) -> DimAround {
        self.dim_around
    }

    /// the border overlay this view's rules resolve over the global and
    /// layout policy
    pub fn border(self) -> BorderOverride {
        self.border
    }

    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// optional per-view mode override
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    pub fn shadow(self) -> Option<bool> {
        self.shadow
    }

    pub fn block_out_from(self) -> BlockOutFrom {
        self.block_out.from
    }

    pub fn block_out(self) -> BlockOut {
        self.block_out
    }

    pub fn draws_identically(self, other: Self) -> bool {
        let visual = |appearance: Self| Self {
            idle_inhibit: IdleInhibitMode::None,
            render_unfocused: false,
            block_out: BlockOut::default(),
            ..appearance
        };
        visual(self) == visual(other)
    }

    pub fn captures_identically(self, other: Self) -> bool {
        self.block_out.same_capture(other.block_out)
    }

    pub fn idle_inhibit(self) -> IdleInhibitMode {
        self.idle_inhibit
    }

    pub fn render_unfocused(self) -> bool {
        self.render_unfocused
    }

    /// effective appearance inherited by this view's XDG popups
    pub fn popups(self) -> PopupAppearance {
        self.popups
    }
}

/// properties contributed by one matching live appearance rule
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppearancePolicy {
    opacity: Option<ViewOpacity>,
    unfocused_opacity: Option<ViewOpacity>,
    dragged_opacity: Option<ViewOpacity>,
    fullscreen_opacity: Option<ViewOpacity>,
    dim_inactive: Option<ViewDim>,
    dim_around: Option<DimAround>,
    border: BorderOverride,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    shadow: Option<bool>,
    idle_inhibit: Option<IdleInhibitMode>,
    render_unfocused: Option<bool>,
    block_out: BlockOutOverride,
}

impl AppearancePolicy {
    #[expect(
        clippy::too_many_arguments,
        reason = "one rule contributes every live appearance property independently"
    )]
    pub(crate) fn new(
        opacity: OpacityStates,
        dim_inactive: Option<ViewDim>,
        border: BorderOverride,
        blur: Option<bool>,
        blur_mode: Option<BlurMode>,
        shadow: Option<bool>,
        idle_inhibit: Option<IdleInhibitMode>,
        render_unfocused: Option<bool>,
        block_out: BlockOutOverride,
    ) -> Self {
        Self {
            opacity: opacity.focused,
            unfocused_opacity: opacity.unfocused,
            dragged_opacity: opacity.dragged,
            fullscreen_opacity: opacity.fullscreen,
            dim_inactive,
            dim_around: None,
            border,
            blur,
            blur_mode,
            shadow,
            idle_inhibit,
            render_unfocused,
            block_out,
        }
    }

    /// the same policy, also contributing a dimmer
    pub(crate) const fn with_dim_around(mut self, dim_around: Option<DimAround>) -> Self {
        self.dim_around = dim_around;
        self
    }

    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    pub fn unfocused_opacity(self) -> Option<ViewOpacity> {
        self.unfocused_opacity
    }

    pub fn dragged_opacity(self) -> Option<ViewOpacity> {
        self.dragged_opacity
    }

    /// opacity for covering fullscreen windows
    pub fn fullscreen_opacity(self) -> Option<ViewOpacity> {
        self.fullscreen_opacity
    }

    pub fn dim_inactive(self) -> Option<ViewDim> {
        self.dim_inactive
    }

    pub fn dim_around(self) -> Option<DimAround> {
        self.dim_around
    }

    /// border fields this rule contributes
    pub fn border(self) -> BorderOverride {
        self.border
    }

    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    pub fn shadow(self) -> Option<bool> {
        self.shadow
    }

    pub(crate) fn block_out(self) -> BlockOutOverride {
        self.block_out
    }

    pub fn idle_inhibit(self) -> Option<IdleInhibitMode> {
        self.idle_inhibit
    }

    pub fn render_unfocused(self) -> Option<bool> {
        self.render_unfocused
    }

    pub(crate) fn is_empty(self) -> bool {
        self.opacity.is_none()
            && self.unfocused_opacity.is_none()
            && self.dragged_opacity.is_none()
            && self.fullscreen_opacity.is_none()
            && self.dim_inactive.is_none()
            && self.dim_around.is_none()
            && self.border.is_empty()
            && self.blur.is_none()
            && self.blur_mode.is_none()
            && self.shadow.is_none()
            && self.idle_inhibit.is_none()
            && self.render_unfocused.is_none()
            && self.block_out == BlockOutOverride::default()
    }
}

pub fn resolve_view_appearance(
    window: WindowConfig,
    rules: &[WindowRule],
    identity: &ViewIdentity,
) -> ViewAppearance {
    let mut resolved = ViewAppearance {
        opacity: window.opacity(),
        unfocused_opacity: window.unfocused_opacity(),
        dragged_opacity: window.dragged_opacity(),
        fullscreen_opacity: window.fullscreen_opacity(),
        dim_inactive: window.dim_inactive(),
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
            if let Some(opacity) = policy.dragged_opacity {
                resolved.dragged_opacity = Some(opacity);
            }
            if let Some(opacity) = policy.fullscreen_opacity {
                resolved.fullscreen_opacity = Some(opacity);
            }
            if let Some(dim) = policy.dim_inactive {
                resolved.dim_inactive = dim;
            }
            if let Some(dim) = policy.dim_around {
                resolved.dim_around = dim;
            }
            resolved.border.overlay(policy.border);
            if let Some(blur) = policy.blur {
                resolved.blur = Some(blur);
            }
            if let Some(mode) = policy.blur_mode {
                resolved.blur_mode = Some(mode);
            }
            if let Some(shadow) = policy.shadow {
                resolved.shadow = Some(shadow);
            }
            if let Some(mode) = policy.idle_inhibit {
                resolved.idle_inhibit = mode;
            }
            if let Some(render_unfocused) = policy.render_unfocused {
                resolved.render_unfocused = render_unfocused;
            }
            resolved.block_out = policy.block_out.apply(resolved.block_out);
            resolved.popups.overlay(rule.popup_policy);
        }
    }
    resolved
}
