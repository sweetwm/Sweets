pub(crate) mod lua;

use crate::{BlurMode, CornerRadius, ViewIdentity, WindowConfig, WindowRule};

/// Finite whole-content opacity selected by Sweets policy
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewOpacity(f32);

impl ViewOpacity {
    /// Fully transparent content
    pub const TRANSPARENT: Self = Self(0.0);
    /// Fully opaque compositor policy
    pub const OPAQUE: Self = Self(1.0);

    /// Validates a finite value in the inclusive `0.0..=1.0` range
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

/// How far an unfocused window's own content is darkened, `0.0` disabling it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewDim(f32);

impl ViewDim {
    /// No darkening at all, which is also what a focused window resolves
    pub const NONE: Self = Self(0.0);

    /// Validates a finite value in the inclusive `0.0..=1.0` range
    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.0..=1.0).contains(&value)).then_some(Self(value as f32))
    }

    /// Renderer overlay alpha
    pub fn value(self) -> f32 {
        self.0
    }

    /// Whether this dim draws nothing, so the render path emits no term at all
    /// rather than compositing a fully transparent one every frame
    pub fn is_none(self) -> bool {
        self.0 <= 0.0
    }

    /// Clamps a computed renderer alpha into the validated range
    pub fn clamped(value: f32) -> Self {
        Self::new(f64::from(value.clamp(0.0, 1.0))).unwrap_or(Self::NONE)
    }
}

// ViewDim can contain only finite values, so its equality is reflexive
impl Eq for ViewDim {}

impl Default for ViewDim {
    fn default() -> Self {
        Self::NONE
    }
}

/// The live facts one view's `dim_inactive` resolves through
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DimState {
    focused: bool,
    fullscreen: bool,
}

impl DimState {
    /// The state resolved from the two facts that decide it
    pub const fn new(focused: bool, fullscreen: bool) -> Self {
        Self {
            focused,
            fullscreen,
        }
    }
}

/// The opacity values one `opacity` field contributes, each absent unless the
/// field named it
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpacityStates {
    /// Opacity while the view holds focus
    pub focused: Option<ViewOpacity>,
    /// Opacity while another view holds focus
    pub unfocused: Option<ViewOpacity>,
    /// Opacity while a pointer move grab is carrying the view
    pub dragged: Option<ViewOpacity>,
}

impl OpacityStates {
    /// Whether this field named no state at all
    pub const fn is_empty(self) -> bool {
        self.focused.is_none() && self.unfocused.is_none() && self.dragged.is_none()
    }
}

/// The focus and drag state one view's configured opacity resolves through
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpacityState {
    focused: bool,
    dragged: bool,
}

impl OpacityState {
    /// A view holding focus that no pointer move grab is carrying
    pub const FOCUSED: Self = Self {
        focused: true,
        dragged: false,
    };
    /// A view another view holds focus over, and no pointer grab is carrying
    pub const UNFOCUSED: Self = Self {
        focused: false,
        dragged: false,
    };

    /// The state resolved from the two facts that decide it
    pub const fn new(focused: bool, dragged: bool) -> Self {
        Self { focused, dragged }
    }

    /// Whether this state holds focus, independently of the drag
    pub const fn focused(self) -> bool {
        self.focused
    }
}

/// Which capture paths a window or layer surface is replaced by a solid
/// rectangle in
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlockOutFrom {
    #[default]
    None,
    Screencast,
    ScreenCapture,
}

impl BlockOutFrom {
    /// Parses one configured value
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "screencast" => Some(Self::Screencast),
            "screen_capture" => Some(Self::ScreenCapture),
            _ => None,
        }
    }

    /// Stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Screencast => "screencast",
            Self::ScreenCapture => "screen_capture",
        }
    }

    /// Whether this mode blocks a capture of the given kind
    pub fn blocks(self, capture: CaptureKind) -> bool {
        match self {
            Self::None => false,
            Self::Screencast => capture == CaptureKind::Stream,
            Self::ScreenCapture => true,
        }
    }
}

/// What one capture request is, as far as a block-out rule can observe
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureKind {
    Stream,
    OneShot,
}

/// When one window's rule holds the session's idle timers off
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IdleInhibitMode {
    #[default]
    None,
    Always,
    Focus,
    Fullscreen,
}

impl IdleInhibitMode {
    /// Parses one configured value
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "always" => Some(Self::Always),
            "focus" => Some(Self::Focus),
            "fullscreen" => Some(Self::Fullscreen),
            _ => None,
        }
    }

    /// Stable diagnostic name
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Always => "always",
            Self::Focus => "focus",
            Self::Fullscreen => "fullscreen",
        }
    }

    /// Whether this mode holds inhibition for a view in one live state
    pub fn satisfied(self, state: IdleInhibitState) -> bool {
        // Every mode requires the view to be drawn, which is the same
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

/// The live facts one view's `idle_inhibit` mode resolves through
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IdleInhibitState {
    visible: bool,
    focused: bool,
    fullscreen: bool,
}

impl IdleInhibitState {
    /// The state resolved from the three facts that decide it
    pub const fn new(visible: bool, focused: bool, fullscreen: bool) -> Self {
        Self {
            visible,
            focused,
            fullscreen,
        }
    }
}

/// Effective compositor appearance for XDG popups owned by one matched root
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PopupAppearance {
    opacity: ViewOpacity,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    corner_radius: Option<CornerRadius>,
}

impl PopupAppearance {
    /// Whole-popup surface-tree opacity, independent from the owning root
    pub fn opacity(self) -> ViewOpacity {
        self.opacity
    }

    /// Optional compositor force or veto selected for XDG popups
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional popup-specific blur mode override
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional corner radius used to clip popup backdrop effects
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

    /// Optional whole-popup opacity contributed by this rule
    pub fn opacity(self) -> Option<ViewOpacity> {
        self.opacity
    }

    /// Optional popup blur force or veto contributed by this rule
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional popup blur mode contributed by this rule
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional popup backdrop-effect corner radius contributed by this rule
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

/// Effective live compositor appearance for one managed view
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ViewAppearance {
    opacity: ViewOpacity,
    unfocused_opacity: ViewOpacity,
    dragged_opacity: Option<ViewOpacity>,
    dim_inactive: ViewDim,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    shadow: Option<bool>,
    idle_inhibit: IdleInhibitMode,
    render_unfocused: bool,
    block_out_from: BlockOutFrom,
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

    /// Whole-content opacity applied while a pointer move grab carries the
    /// view, absent when no layer named one
    pub fn dragged_opacity(self) -> Option<ViewOpacity> {
        self.dragged_opacity
    }

    /// The opacity this view is drawn with in one focus and drag state
    pub fn opacity_for(self, state: OpacityState) -> ViewOpacity {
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

    /// Configured darkening applied while another view holds focus
    pub fn dim_inactive(self) -> ViewDim {
        self.dim_inactive
    }

    /// The darkening this view is drawn with in one focus and cover state
    pub fn dim_for(self, state: DimState) -> ViewDim {
        if state.focused || state.fullscreen {
            return ViewDim::NONE;
        }
        self.dim_inactive
    }

    /// Optional compositor force/veto selected by matching rules
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view mode override.
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional compositor force/veto of this view's drop shadow
    pub fn shadow(self) -> Option<bool> {
        self.shadow
    }

    /// Which capture paths replace this view with a solid rectangle
    pub fn block_out_from(self) -> BlockOutFrom {
        self.block_out_from
    }

    /// Whether two resolved appearances draw identically on the display
    pub fn draws_identically(self, other: Self) -> bool {
        let visual = |appearance: Self| Self {
            idle_inhibit: IdleInhibitMode::None,
            render_unfocused: false,
            block_out_from: BlockOutFrom::None,
            ..appearance
        };
        visual(self) == visual(other)
    }

    /// Whether two resolved appearances hand a capture the same content
    pub fn captures_identically(self, other: Self) -> bool {
        self.block_out_from == other.block_out_from
    }

    /// Effective idle-inhibition mode selected by matching rules
    pub fn idle_inhibit(self) -> IdleInhibitMode {
        self.idle_inhibit
    }

    /// Whether this view keeps receiving frame callbacks while it is drawn
    /// nowhere, at the configured cap
    pub fn render_unfocused(self) -> bool {
        self.render_unfocused
    }

    /// Effective appearance inherited by this view's XDG popups
    pub fn popups(self) -> PopupAppearance {
        self.popups
    }
}

/// Properties contributed by one matching live appearance rule
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppearancePolicy {
    opacity: Option<ViewOpacity>,
    unfocused_opacity: Option<ViewOpacity>,
    dragged_opacity: Option<ViewOpacity>,
    dim_inactive: Option<ViewDim>,
    blur: Option<bool>,
    blur_mode: Option<BlurMode>,
    shadow: Option<bool>,
    idle_inhibit: Option<IdleInhibitMode>,
    render_unfocused: Option<bool>,
    block_out_from: Option<BlockOutFrom>,
}

impl AppearancePolicy {
    #[expect(
        clippy::too_many_arguments,
        reason = "one rule contributes every live appearance property independently"
    )]
    pub(crate) fn new(
        opacity: OpacityStates,
        dim_inactive: Option<ViewDim>,
        blur: Option<bool>,
        blur_mode: Option<BlurMode>,
        shadow: Option<bool>,
        idle_inhibit: Option<IdleInhibitMode>,
        render_unfocused: Option<bool>,
        block_out_from: Option<BlockOutFrom>,
    ) -> Self {
        Self {
            opacity: opacity.focused,
            unfocused_opacity: opacity.unfocused,
            dragged_opacity: opacity.dragged,
            dim_inactive,
            blur,
            blur_mode,
            shadow,
            idle_inhibit,
            render_unfocused,
            block_out_from,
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

    /// Optional dragged whole-content opacity contributed by this rule
    pub fn dragged_opacity(self) -> Option<ViewOpacity> {
        self.dragged_opacity
    }

    /// Optional unfocused darkening contributed by this rule
    pub fn dim_inactive(self) -> Option<ViewDim> {
        self.dim_inactive
    }

    /// Optional compositor force/veto contributed by this rule
    pub fn blur(self) -> Option<bool> {
        self.blur
    }

    /// Optional per-view blur mode contributed by this rule
    pub fn blur_mode(self) -> Option<BlurMode> {
        self.blur_mode
    }

    /// Optional drop-shadow force/veto contributed by this rule
    pub fn shadow(self) -> Option<bool> {
        self.shadow
    }

    /// Optional capture block-out contributed by this rule
    pub fn block_out_from(self) -> Option<BlockOutFrom> {
        self.block_out_from
    }

    /// Optional idle-inhibition mode contributed by this rule
    pub fn idle_inhibit(self) -> Option<IdleInhibitMode> {
        self.idle_inhibit
    }

    /// Optional hidden-surface pacing opt-in contributed by this rule
    pub fn render_unfocused(self) -> Option<bool> {
        self.render_unfocused
    }

    pub(crate) fn is_empty(self) -> bool {
        self.opacity.is_none()
            && self.unfocused_opacity.is_none()
            && self.dragged_opacity.is_none()
            && self.dim_inactive.is_none()
            && self.blur.is_none()
            && self.blur_mode.is_none()
            && self.shadow.is_none()
            && self.idle_inhibit.is_none()
            && self.render_unfocused.is_none()
            && self.block_out_from.is_none()
    }
}

/// Resolves effective appearance from ordered validated rules
pub fn resolve_view_appearance(
    window: WindowConfig,
    rules: &[WindowRule],
    identity: &ViewIdentity,
) -> ViewAppearance {
    let mut resolved = ViewAppearance {
        opacity: window.opacity(),
        unfocused_opacity: window.unfocused_opacity(),
        dragged_opacity: window.dragged_opacity(),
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
            if let Some(dim) = policy.dim_inactive {
                resolved.dim_inactive = dim;
            }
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
            if let Some(block_out_from) = policy.block_out_from {
                resolved.block_out_from = block_out_from;
            }
            resolved.popups.overlay(rule.popup_policy);
        }
    }
    resolved
}
