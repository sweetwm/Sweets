pub(crate) mod curve;
pub(crate) mod lua;
mod shader;

pub use curve::AnimationCurve;
pub use shader::{ANIMATION_SHADER_MAX_BYTES, AnimationShader, AnimationShaders};

/// maximum configured animation duration in milliseconds
pub const ANIMATION_DURATION_MAX_MS: u16 = 5_000;

/// validated animation duration in integer milliseconds
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AnimationDuration(u16);

impl AnimationDuration {
    pub const MIN_MS: u16 = 0;
    pub const MAX_MS: u16 = ANIMATION_DURATION_MAX_MS;

    pub const fn new(milliseconds: u16) -> Option<Self> {
        if milliseconds <= Self::MAX_MS {
            Some(Self(milliseconds))
        } else {
            None
        }
    }

    pub const fn milliseconds(self) -> u16 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// common enabled/duration/curve settings for one transition family
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnimationSpec {
    enabled: bool,
    duration: AnimationDuration,
    curve: AnimationCurve,
}

impl AnimationSpec {
    const fn with_duration(milliseconds: u16) -> Self {
        Self {
            enabled: true,
            duration: AnimationDuration(milliseconds),
            curve: AnimationCurve::DEFAULT,
        }
    }

    pub const fn enabled(self) -> bool {
        self.enabled
    }

    pub const fn duration(self) -> AnimationDuration {
        self.duration
    }

    pub const fn curve(self) -> AnimationCurve {
        self.curve
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn set_duration(&mut self, duration: AnimationDuration) {
        self.duration = duration;
    }

    pub(crate) fn set_curve(&mut self, curve: AnimationCurve) {
        self.curve = curve;
    }
}

impl Default for AnimationSpec {
    fn default() -> Self {
        Self::with_duration(220)
    }
}

/// whole window visual selected for an opening or closing transition
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowAnimationType {
    #[default]
    Fade,
    Zoom,
    Slide,
    /// drawn by the family's user shader, only where a section accepts one
    Shader,
}

impl WindowAnimationType {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "fade" => Some(Self::Fade),
            "zoom" => Some(Self::Zoom),
            "slide" => Some(Self::Slide),
            "shader" => Some(Self::Shader),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Zoom => "zoom",
            Self::Slide => "slide",
            Self::Shader => "shader",
        }
    }
}

/// direction of the hidden endpoint for whole window slide
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowAnimationDirection {
    Left,
    Right,
    Up,
    #[default]
    Down,
}

impl WindowAnimationDirection {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
        }
    }

    pub const fn offset(self, distance: WindowAnimationDistance) -> (i32, i32) {
        let distance = distance.value() as i32;
        match self {
            Self::Left => (-distance, 0),
            Self::Right => (distance, 0),
            Self::Up => (0, -distance),
            Self::Down => (0, distance),
        }
    }
}

/// logical pixel distance for a whole object slide
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowAnimationDistance(u32);

impl WindowAnimationDistance {
    pub const MIN: u16 = 0;
    pub const MAX: u16 = 4096;
    pub const RESOLVED_MAX: u32 = 32_768;

    pub const fn new(value: u16) -> Option<Self> {
        if value <= Self::MAX {
            Some(Self(value as u32))
        } else {
            None
        }
    }

    pub const fn resolved(value: u32) -> Self {
        if value > Self::RESOLVED_MAX {
            Self(Self::RESOLVED_MAX)
        } else {
            Self(value)
        }
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

/// finite hidden endpoint scale for a whole window zoom
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowAnimationScale(f64);

impl WindowAnimationScale {
    pub const MIN: f64 = 0.1;
    pub const MAX: f64 = 1.0;
    pub const DEFAULT: Self = Self(0.8);

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (Self::MIN..=Self::MAX).contains(&value)).then_some(Self(value))
    }

    pub const fn value(self) -> f64 {
        self.0
    }
}

// construction rejects non-finite values, so equality is reflexive
impl Eq for WindowAnimationScale {}

impl Default for WindowAnimationScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// which way a whole object slide travels
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SlideOrigin {
    #[default]
    Auto,
    Fixed(WindowAnimationDirection),
}

impl SlideOrigin {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            other => WindowAnimationDirection::parse(other).map(Self::Fixed),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fixed(direction) => direction.name(),
        }
    }
}

/// where slide travels when nothing can be derived: the object rises from
/// below and leaves downward, which is the ordinary motion for the centred,
/// unanchored thing this is mostly reached for
pub const EDGELESS_DIRECTION: WindowAnimationDirection = WindowAnimationDirection::Down;

/// how far a whole object slide travels
///
/// Edge is only answerable by the compositor, because it is a function of the
/// object's own size and position: a corner anchored notification clears its
/// edge in its own width while a centred launcher crosses half the output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SlideDistance {
    /// the smallest travel carrying the object entirely outside the edge it
    /// slides toward
    #[default]
    Edge,
    /// one fixed number of logical pixels, whatever the object is
    Fixed(WindowAnimationDistance),
}

impl SlideDistance {
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Edge => "auto",
            Self::Fixed(_) => "fixed",
        }
    }

    /// this policy applied to one caller measured clearing distance
    pub const fn resolve(self, clearing: WindowAnimationDistance) -> WindowAnimationDistance {
        match self {
            Self::Edge => clearing,
            Self::Fixed(distance) => distance,
        }
    }
}

/// window transition settings retain effect specific tuning beside common timing
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowAnimationSpec {
    animation: AnimationSpec,
    effect: WindowAnimationType,
    /// whether a slide also fades, which `type = "slide_fade"` asks for
    slide_fades: bool,
    scale: WindowAnimationScale,
    origin: SlideOrigin,
    distance: SlideDistance,
}

impl WindowAnimationSpec {
    const fn with_duration(milliseconds: u16) -> Self {
        Self {
            animation: AnimationSpec::with_duration(milliseconds),
            effect: WindowAnimationType::Fade,
            slide_fades: false,
            scale: WindowAnimationScale::DEFAULT,
            origin: SlideOrigin::Auto,
            distance: SlideDistance::Edge,
        }
    }

    pub const fn animation(self) -> AnimationSpec {
        self.animation
    }

    pub const fn enabled(self) -> bool {
        self.animation.enabled()
    }

    pub const fn duration(self) -> AnimationDuration {
        self.animation.duration()
    }

    pub const fn curve(self) -> AnimationCurve {
        self.animation.curve()
    }

    pub const fn effect(self) -> WindowAnimationType {
        self.effect
    }

    pub const fn scale(self) -> WindowAnimationScale {
        self.scale
    }

    pub const fn origin(self) -> SlideOrigin {
        self.origin
    }

    pub const fn distance(self) -> SlideDistance {
        self.distance
    }

    pub const fn slide_fades(self) -> bool {
        self.slide_fades
    }

    /// direction before distance because edge distance depends on chosen direction
    pub fn resolve(
        self,
        derive: impl FnOnce() -> Option<WindowAnimationDirection>,
        clearing: impl FnOnce(WindowAnimationDirection) -> WindowAnimationDistance,
    ) -> (WindowAnimationDirection, WindowAnimationDistance) {
        let direction = match self.origin {
            SlideOrigin::Fixed(direction) => direction,
            SlideOrigin::Auto => derive().unwrap_or(EDGELESS_DIRECTION),
        };
        let distance = match self.distance {
            SlideDistance::Fixed(distance) => distance,
            SlideDistance::Edge => clearing(direction),
        };
        (direction, distance)
    }

    /// the alpha this spec projects for one visibility sample
    ///
    /// a slide travels in from beyond the edge it is heading for, already
    /// whole, so driving its alpha from the same progress that drives its
    /// offset makes `slide` read as a fade that happens to move. `slide_fade`
    /// asks for both
    pub fn projected_alpha(self, alpha: f32) -> f32 {
        if self.effect == WindowAnimationType::Slide && !self.slide_fades {
            1.0
        } else {
            alpha
        }
    }

    pub(crate) fn animation_mut(&mut self) -> &mut AnimationSpec {
        &mut self.animation
    }

    pub(crate) fn set_effect(&mut self, effect: WindowAnimationType) {
        self.effect = effect;
    }

    pub(crate) fn set_scale(&mut self, scale: WindowAnimationScale) {
        self.scale = scale;
    }

    pub(crate) fn set_origin(&mut self, origin: SlideOrigin) {
        self.origin = origin;
    }

    pub(crate) fn set_distance(&mut self, distance: SlideDistance) {
        self.distance = distance;
    }

    pub(crate) fn set_slide_fades(&mut self, slide_fades: bool) {
        self.slide_fades = slide_fades;
    }
}

impl Default for WindowAnimationSpec {
    fn default() -> Self {
        Self::with_duration(160)
    }
}

/// compatibility name retained for the already public opening policy
pub type WindowOpenAnimationSpec = WindowAnimationSpec;

/// the three whole window transition families that may use opening rules
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAnimationFamily {
    Open,
    Close,
    Minimize,
}

/// fields from one rule, retained separately so later rules overlay field by field
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowAnimationPatch {
    pub(crate) effect: Option<(WindowAnimationType, bool)>,
    pub(crate) scale: Option<WindowAnimationScale>,
    pub(crate) origin: Option<SlideOrigin>,
    pub(crate) distance: Option<SlideDistance>,
    pub(crate) duration: Option<AnimationDuration>,
    pub(crate) curve: Option<AnimationCurve>,
}

impl WindowAnimationPatch {
    fn overlay(&mut self, later: Self) {
        if later.effect.is_some() {
            self.effect = later.effect;
        }
        if later.scale.is_some() {
            self.scale = later.scale;
        }
        if later.origin.is_some() {
            self.origin = later.origin;
        }
        if later.distance.is_some() {
            self.distance = later.distance;
        }
        if later.duration.is_some() {
            self.duration = later.duration;
        }
        if later.curve.is_some() {
            self.curve = later.curve;
        }
    }

    fn apply(self, mut spec: WindowAnimationSpec) -> WindowAnimationSpec {
        if let Some((effect, slide_fades)) = self.effect {
            spec.set_effect(effect);
            spec.set_slide_fades(slide_fades);
        }
        if let Some(scale) = self.scale {
            spec.set_scale(scale);
        }
        if let Some(origin) = self.origin {
            spec.set_origin(origin);
        }
        if let Some(distance) = self.distance {
            spec.set_distance(distance);
        }
        if let Some(duration) = self.duration {
            spec.animation_mut().set_duration(duration);
        }
        if let Some(curve) = self.curve {
            spec.animation_mut().set_curve(curve);
        }
        spec
    }

    pub(crate) fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// one familys rule, either refusing it or overlaying selected style fields
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAnimationFamilyRule {
    Disabled,
    Style(WindowAnimationPatch),
}

impl WindowAnimationFamilyRule {
    fn overlay(&mut self, later: Self) {
        match (self, later) {
            (Self::Style(current), Self::Style(patch)) => current.overlay(patch),
            (current, later) => *current = later,
        }
    }
}

/// retained animation policy from ordered opening rules
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowAnimationRule {
    enabled: Option<bool>,
    open: Option<WindowAnimationFamilyRule>,
    close: Option<WindowAnimationFamilyRule>,
    minimize: Option<WindowAnimationFamilyRule>,
}

impl WindowAnimationRule {
    pub(crate) fn from_enabled(enabled: bool) -> Self {
        Self {
            enabled: Some(enabled),
            ..Self::default()
        }
    }

    pub(crate) fn set_family(
        &mut self,
        family: WindowAnimationFamily,
        rule: WindowAnimationFamilyRule,
    ) {
        *self.family_mut(family) = Some(rule);
    }

    pub(crate) fn is_empty(self) -> bool {
        self.enabled.is_none()
            && self.open.is_none()
            && self.close.is_none()
            && self.minimize.is_none()
    }

    pub(crate) fn overlay(&mut self, later: Self) {
        if later.enabled.is_some() {
            *self = later;
            return;
        }
        for (family, rule) in [
            (WindowAnimationFamily::Open, later.open),
            (WindowAnimationFamily::Close, later.close),
            (WindowAnimationFamily::Minimize, later.minimize),
        ] {
            if let Some(rule) = rule {
                match self.family_mut(family) {
                    Some(current) => current.overlay(rule),
                    slot @ None => *slot = Some(rule),
                }
            }
        }
    }

    fn family(self, family: WindowAnimationFamily) -> Option<WindowAnimationFamilyRule> {
        match family {
            WindowAnimationFamily::Open => self.open,
            WindowAnimationFamily::Close => self.close,
            WindowAnimationFamily::Minimize => self.minimize,
        }
    }

    fn family_mut(
        &mut self,
        family: WindowAnimationFamily,
    ) -> &mut Option<WindowAnimationFamilyRule> {
        match family {
            WindowAnimationFamily::Open => &mut self.open,
            WindowAnimationFamily::Close => &mut self.close,
            WindowAnimationFamily::Minimize => &mut self.minimize,
        }
    }

    /// the retained whole window boolean, when one was declared
    pub fn enabled(self) -> Option<bool> {
        self.enabled
    }

    /// effective spec and whether a rule supplied its style "None" opts out
    pub fn resolve(
        self,
        family: WindowAnimationFamily,
        global: WindowAnimationSpec,
    ) -> Option<(WindowAnimationSpec, bool)> {
        match self.family(family) {
            Some(WindowAnimationFamilyRule::Disabled) => None,
            Some(WindowAnimationFamilyRule::Style(patch)) => Some((patch.apply(global), true)),
            None if self.enabled == Some(false) => None,
            None => Some((global, false)),
        }
    }
}

/// layer-shell transition settings using the shared whole object visual policy
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LayerAnimationSpec {
    visual: WindowAnimationSpec,
}

impl LayerAnimationSpec {
    pub const fn origin(self) -> SlideOrigin {
        self.visual.origin()
    }

    /// the whole object visual this layer spec wraps
    pub const fn visual(self) -> WindowAnimationSpec {
        self.visual
    }

    pub const fn animation(self) -> AnimationSpec {
        self.visual.animation()
    }

    pub const fn enabled(self) -> bool {
        self.visual.enabled()
    }

    pub const fn duration(self) -> AnimationDuration {
        self.visual.duration()
    }

    pub const fn curve(self) -> AnimationCurve {
        self.visual.curve()
    }

    pub const fn effect(self) -> WindowAnimationType {
        self.visual.effect()
    }

    pub const fn distance(self) -> SlideDistance {
        self.visual.distance()
    }

    pub const fn slide_fades(self) -> bool {
        self.visual.slide_fades()
    }

    pub const EDGELESS_DIRECTION: WindowAnimationDirection = EDGELESS_DIRECTION;

    /// this layer's slide direction and distance without changing the stored policy
    pub fn resolved(
        self,
        anchor: Option<WindowAnimationDirection>,
        clearing: impl FnOnce(WindowAnimationDirection) -> WindowAnimationDistance,
    ) -> (WindowAnimationDirection, WindowAnimationDistance) {
        self.visual.resolve(|| anchor, clearing)
    }

    pub(crate) fn visual_mut(&mut self) -> &mut WindowAnimationSpec {
        &mut self.visual
    }

    /// the same spec with a `layer_rule` override replacing where a slide
    /// travels from
    #[must_use]
    pub fn with_origin(self, origin: SlideOrigin) -> Self {
        let mut resolved = self;
        resolved.visual.set_origin(origin);
        resolved
    }

    #[must_use]
    pub fn with_distance(self, distance: SlideDistance) -> Self {
        let mut resolved = self;
        resolved.visual.set_distance(distance);
        resolved
    }
}

/// whole overlay visual settings for showing or hiding the special workspace
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpecialWorkspaceAnimationSpec {
    visual: WindowAnimationSpec,
}

impl SpecialWorkspaceAnimationSpec {
    pub const fn visual(self) -> WindowAnimationSpec {
        self.visual
    }

    pub const fn animation(self) -> AnimationSpec {
        self.visual.animation()
    }

    pub const fn enabled(self) -> bool {
        self.visual.enabled()
    }

    pub const fn duration(self) -> AnimationDuration {
        self.visual.duration()
    }

    pub const fn curve(self) -> AnimationCurve {
        self.visual.curve()
    }

    pub const fn effect(self) -> WindowAnimationType {
        self.visual.effect()
    }

    pub const fn scale(self) -> WindowAnimationScale {
        self.visual.scale()
    }

    pub const fn origin(self) -> SlideOrigin {
        self.visual.origin()
    }

    pub const fn distance(self) -> SlideDistance {
        self.visual.distance()
    }

    pub(crate) fn visual_mut(&mut self) -> &mut WindowAnimationSpec {
        &mut self.visual
    }
}

impl Default for SpecialWorkspaceAnimationSpec {
    fn default() -> Self {
        Self {
            visual: WindowAnimationSpec::with_duration(220),
        }
    }
}

/// direction selected for a future workspace switch transition
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WorkspaceAnimationDirection {
    #[default]
    Auto,
    Horizontal,
    Vertical,
}

impl WorkspaceAnimationDirection {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "horizontal" => Some(Self::Horizontal),
            "vertical" => Some(Self::Vertical),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// workspace switch settings retain direction separately from common timing
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkspaceAnimationSpec {
    animation: AnimationSpec,
    direction: WorkspaceAnimationDirection,
}

impl WorkspaceAnimationSpec {
    pub const fn animation(self) -> AnimationSpec {
        self.animation
    }

    pub const fn enabled(self) -> bool {
        self.animation.enabled()
    }

    pub const fn duration(self) -> AnimationDuration {
        self.animation.duration()
    }

    pub const fn curve(self) -> AnimationCurve {
        self.animation.curve()
    }

    pub const fn direction(self) -> WorkspaceAnimationDirection {
        self.direction
    }

    pub(crate) fn animation_mut(&mut self) -> &mut AnimationSpec {
        &mut self.animation
    }

    pub(crate) fn set_direction(&mut self, direction: WorkspaceAnimationDirection) {
        self.direction = direction;
    }
}

impl Default for WorkspaceAnimationSpec {
    fn default() -> Self {
        Self {
            animation: AnimationSpec::with_duration(220),
            direction: WorkspaceAnimationDirection::Auto,
        }
    }
}

/// fully validated animation policy owned independently of the Lua VM
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnimationsConfig {
    enabled: bool,
    window_move: AnimationSpec,
    border: AnimationSpec,
    window_opacity: AnimationSpec,
    window_open: WindowOpenAnimationSpec,
    window_close: WindowAnimationSpec,
    window_minimize: WindowAnimationSpec,
    layer_open: LayerAnimationSpec,
    layer_close: LayerAnimationSpec,
    special_workspace: SpecialWorkspaceAnimationSpec,
    workspace_switch: WorkspaceAnimationSpec,
    overview: AnimationSpec,
}

impl AnimationsConfig {
    /// copies this policy with a runtime master switch
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub const fn enabled(self) -> bool {
        self.enabled
    }

    pub const fn window_move(self) -> AnimationSpec {
        self.window_move
    }

    pub const fn border(self) -> AnimationSpec {
        self.border
    }

    pub const fn window_opacity(self) -> AnimationSpec {
        self.window_opacity
    }

    pub const fn window_open(self) -> WindowOpenAnimationSpec {
        self.window_open
    }

    pub const fn window_close(self) -> WindowAnimationSpec {
        self.window_close
    }

    pub const fn window_minimize(self) -> WindowAnimationSpec {
        self.window_minimize
    }

    pub const fn layer_open(self) -> LayerAnimationSpec {
        self.layer_open
    }

    pub const fn layer_close(self) -> LayerAnimationSpec {
        self.layer_close
    }

    pub const fn special_workspace(self) -> SpecialWorkspaceAnimationSpec {
        self.special_workspace
    }

    pub const fn overview(self) -> AnimationSpec {
        self.overview
    }

    pub(crate) fn overview_mut(&mut self) -> &mut AnimationSpec {
        &mut self.overview
    }

    pub const fn workspace_switch(self) -> WorkspaceAnimationSpec {
        self.workspace_switch
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn window_move_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_move
    }

    pub(crate) fn border_mut(&mut self) -> &mut AnimationSpec {
        &mut self.border
    }

    pub(crate) fn window_opacity_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_opacity
    }

    pub(crate) fn window_open_mut(&mut self) -> &mut WindowOpenAnimationSpec {
        &mut self.window_open
    }

    pub(crate) fn window_close_mut(&mut self) -> &mut WindowAnimationSpec {
        &mut self.window_close
    }

    pub(crate) fn window_minimize_mut(&mut self) -> &mut WindowAnimationSpec {
        &mut self.window_minimize
    }

    pub(crate) fn layer_open_mut(&mut self) -> &mut LayerAnimationSpec {
        &mut self.layer_open
    }

    pub(crate) fn layer_close_mut(&mut self) -> &mut LayerAnimationSpec {
        &mut self.layer_close
    }

    pub(crate) fn special_workspace_mut(&mut self) -> &mut SpecialWorkspaceAnimationSpec {
        &mut self.special_workspace
    }

    pub(crate) fn workspace_switch_mut(&mut self) -> &mut WorkspaceAnimationSpec {
        &mut self.workspace_switch
    }

    /// seed every family from `animations.defaults`
    pub(crate) fn apply_defaults(
        &mut self,
        duration: Option<AnimationDuration>,
        curve: Option<AnimationCurve>,
    ) {
        for spec in self.common_mut() {
            if let Some(duration) = duration {
                spec.set_duration(duration);
            }
            if let Some(curve) = curve {
                spec.set_curve(curve);
            }
        }
    }

    /// the common timing of every family, listed once beside the fields
    fn common_mut(&mut self) -> [&mut AnimationSpec; 11] {
        [
            &mut self.overview,
            &mut self.window_move,
            &mut self.border,
            &mut self.window_opacity,
            self.window_open.animation_mut(),
            self.window_close.animation_mut(),
            self.window_minimize.animation_mut(),
            self.layer_open.visual_mut().animation_mut(),
            self.layer_close.visual_mut().animation_mut(),
            self.special_workspace.visual_mut().animation_mut(),
            self.workspace_switch.animation_mut(),
        ]
    }
}

impl Default for AnimationsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            window_move: AnimationSpec::with_duration(220),
            border: AnimationSpec::with_duration(160),
            // the other half of one focus change, so it shares the border's
            // timing by default rather than reading as a second transition.
            window_opacity: AnimationSpec::with_duration(160),
            window_open: WindowOpenAnimationSpec::default(),
            window_close: WindowAnimationSpec::default(),
            window_minimize: WindowAnimationSpec::default(),
            layer_open: LayerAnimationSpec::default(),
            layer_close: LayerAnimationSpec::default(),
            special_workspace: SpecialWorkspaceAnimationSpec::default(),
            workspace_switch: WorkspaceAnimationSpec::default(),
            overview: AnimationSpec::with_duration(220),
        }
    }
}
