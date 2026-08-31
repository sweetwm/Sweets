pub(crate) mod lua;

/// Maximum configured animation duration in milliseconds
pub const ANIMATION_DURATION_MAX_MS: u16 = 5_000;

/// Validated animation duration in integer milliseconds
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

/// Validated CSS cubic-bezier control points `(x1, y1, x2, y2)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationCurve {
    control_points: [f64; 4],
}

impl AnimationCurve {
    pub const DEFAULT: Self = Self {
        control_points: [0.33, 1.0, 0.68, 1.0],
    };

    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        let points = [x1, y1, x2, y2];
        (points.iter().all(|point| point.is_finite())
            && (0.0..=1.0).contains(&x1)
            && (0.0..=1.0).contains(&x2)
            && (-4.0..=4.0).contains(&y1)
            && (-4.0..=4.0).contains(&y2))
        .then_some(Self {
            control_points: points,
        })
    }

    pub const fn control_points(self) -> [f64; 4] {
        self.control_points
    }
}

// Construction rejects non-finite values, so equality is reflexive.
impl Eq for AnimationCurve {}

impl Default for AnimationCurve {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Common enabled/duration/curve settings for one transition family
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

/// Whole-window visual selected for an opening or closing transition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowAnimationType {
    #[default]
    Fade,
    Zoom,
    Slide,
}

impl WindowAnimationType {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "fade" => Some(Self::Fade),
            "zoom" => Some(Self::Zoom),
            "slide" => Some(Self::Slide),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Zoom => "zoom",
            Self::Slide => "slide",
        }
    }
}

/// Direction of the hidden endpoint for a whole-window slide.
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

/// Bounded logical-pixel distance for a whole-window slide.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowAnimationDistance(u16);

impl WindowAnimationDistance {
    pub const MIN: u16 = 0;
    pub const MAX: u16 = 4096;
    pub const DEFAULT: Self = Self(48);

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

impl Default for WindowAnimationDistance {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Finite hidden-endpoint scale for a whole-window zoom.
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

// Construction rejects non-finite values, so equality is reflexive.
impl Eq for WindowAnimationScale {}

impl Default for WindowAnimationScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Window transition settings retain effect-specific tuning beside common timing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowAnimationSpec {
    animation: AnimationSpec,
    effect: WindowAnimationType,
    scale: WindowAnimationScale,
    direction: WindowAnimationDirection,
    distance: WindowAnimationDistance,
}

impl WindowAnimationSpec {
    const fn with_duration(milliseconds: u16) -> Self {
        Self {
            animation: AnimationSpec::with_duration(milliseconds),
            effect: WindowAnimationType::Fade,
            scale: WindowAnimationScale::DEFAULT,
            direction: WindowAnimationDirection::Down,
            distance: WindowAnimationDistance::DEFAULT,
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

    pub const fn direction(self) -> WindowAnimationDirection {
        self.direction
    }

    pub const fn distance(self) -> WindowAnimationDistance {
        self.distance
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

    pub(crate) fn set_direction(&mut self, direction: WindowAnimationDirection) {
        self.direction = direction;
    }

    pub(crate) fn set_distance(&mut self, distance: WindowAnimationDistance) {
        self.distance = distance;
    }
}

impl Default for WindowAnimationSpec {
    fn default() -> Self {
        Self::with_duration(160)
    }
}

/// Compatibility name retained for the already-public opening policy.
pub type WindowOpenAnimationSpec = WindowAnimationSpec;

/// Where a layer surface's slide starts from.
///
/// A window has no equivalent: it is placed by the layout and has no edge of
/// its own, so `WindowAnimationDirection` deliberately gains no `Auto` variant
/// it could not answer for. A layer surface does have one, and it told us which
/// through its anchor.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayerSlideOrigin {
    /// Derived from the surface's anchor.
    #[default]
    Anchor,
    /// One fixed direction, whatever the surface is anchored to.
    Fixed(WindowAnimationDirection),
}

impl LayerSlideOrigin {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Anchor),
            other => WindowAnimationDirection::parse(other).map(Self::Fixed),
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Anchor => "auto",
            Self::Fixed(direction) => direction.name(),
        }
    }
}

/// Layer-shell transition settings: a whole-object visual, plus where a slide
/// travels from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayerAnimationSpec {
    visual: WindowAnimationSpec,
    origin: LayerSlideOrigin,
}

impl LayerAnimationSpec {
    pub const fn origin(self) -> LayerSlideOrigin {
        self.origin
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

    pub const fn distance(self) -> WindowAnimationDistance {
        self.visual.distance()
    }

    /// Where a slide travels from when the surface is against no edge at all.
    ///
    /// It rises from below and leaves downward, which is the ordinary launcher
    /// motion and what the one population this is reached for - a centred,
    /// unanchored launcher - almost always wants.
    pub const EDGELESS_DIRECTION: WindowAnimationDirection = WindowAnimationDirection::Down;

    /// The visual to run, once the caller has resolved which edge the surface
    /// is against.
    ///
    /// `None` means it is against no edge - unanchored, or anchored to all four
    /// or to two opposite ones - and the slide falls back to
    /// [`Self::EDGELESS_DIRECTION`] rather than being rewritten into a fade.
    ///
    /// It was a fade until daily use rejected it: `type` decides whether the
    /// surface travels and `direction` decides which way, so an anchor that
    /// resolves nothing must not overrule the effect the user configured. A
    /// centred launcher has no edge to name, but `direction` does not mean "the
    /// screen edge it comes from" for any other family either - a window has no
    /// edge and slides a bounded distance - so the fallback uses the meaning the
    /// field already has everywhere else rather than inventing geometry.
    ///
    /// An explicitly configured direction ignores the anchor, because the user
    /// named one.
    pub fn resolved(self, anchor: Option<WindowAnimationDirection>) -> WindowAnimationSpec {
        let mut visual = self.visual;
        let direction = match self.origin {
            LayerSlideOrigin::Fixed(direction) => direction,
            LayerSlideOrigin::Anchor => anchor.unwrap_or(Self::EDGELESS_DIRECTION),
        };
        visual.set_direction(direction);
        visual
    }

    pub(crate) fn visual_mut(&mut self) -> &mut WindowAnimationSpec {
        &mut self.visual
    }

    /// The same spec with a `layer_rule` override replacing where a slide
    /// travels from
    #[must_use]
    pub fn with_origin(self, origin: LayerSlideOrigin) -> Self {
        Self { origin, ..self }
    }

    pub(crate) fn set_origin(&mut self, origin: LayerSlideOrigin) {
        self.origin = origin;
    }
}

impl Default for LayerAnimationSpec {
    fn default() -> Self {
        Self {
            visual: WindowAnimationSpec::default(),
            origin: LayerSlideOrigin::Anchor,
        }
    }
}

/// Whole-overlay visual settings for showing or hiding the special workspace.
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

    pub const fn direction(self) -> WindowAnimationDirection {
        self.visual.direction()
    }

    pub const fn distance(self) -> WindowAnimationDistance {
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

/// Direction selected for a future workspace-switch transition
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

/// Workspace-switch settings retain direction separately from common timing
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

/// Fully validated animation policy owned independently of the Lua VM
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnimationsConfig {
    enabled: bool,
    window_move: AnimationSpec,
    window_resize: AnimationSpec,
    window_open: WindowOpenAnimationSpec,
    window_close: WindowAnimationSpec,
    window_minimize: WindowAnimationSpec,
    layer_open: LayerAnimationSpec,
    layer_close: LayerAnimationSpec,
    special_workspace: SpecialWorkspaceAnimationSpec,
    workspace_switch: WorkspaceAnimationSpec,
}

impl AnimationsConfig {
    pub const fn enabled(self) -> bool {
        self.enabled
    }

    pub const fn window_move(self) -> AnimationSpec {
        self.window_move
    }

    pub const fn window_resize(self) -> AnimationSpec {
        self.window_resize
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

    pub const fn workspace_switch(self) -> WorkspaceAnimationSpec {
        self.workspace_switch
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn window_move_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_move
    }

    pub(crate) fn window_resize_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_resize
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
}

impl Default for AnimationsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            window_move: AnimationSpec::with_duration(220),
            window_resize: AnimationSpec::with_duration(220),
            window_open: WindowOpenAnimationSpec::default(),
            window_close: WindowAnimationSpec::default(),
            window_minimize: WindowAnimationSpec::default(),
            layer_open: LayerAnimationSpec::default(),
            layer_close: LayerAnimationSpec::default(),
            special_workspace: SpecialWorkspaceAnimationSpec::default(),
            workspace_switch: WorkspaceAnimationSpec::default(),
        }
    }
}
