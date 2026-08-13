/// Maximum configured animation duration in milliseconds.
pub const ANIMATION_DURATION_MAX_MS: u16 = 5_000;

/// Validated animation duration in integer milliseconds.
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

/// Validated CSS cubic-bezier control points `(x1, y1, x2, y2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationCurve {
    control_points: [f64; 4],
}

impl AnimationCurve {
    pub const DEFAULT: Self = Self {
        control_points: [0.33, 1.0, 0.68, 1.0],
    };

    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Option<Self> {
        let values = [x1, y1, x2, y2];
        (values.iter().all(|value| value.is_finite())
            && (0.0..=1.0).contains(&x1)
            && (0.0..=1.0).contains(&x2)
            && (-4.0..=4.0).contains(&y1)
            && (-4.0..=4.0).contains(&y2))
        .then_some(Self {
            control_points: values,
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

/// Common enabled/duration/curve settings for one transition family.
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
        Self::with_duration(250)
    }
}

/// Direction selected for workspace-switch motion.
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

/// Workspace-switch animation settings.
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

/// Whole-window visual selected for the first managed map.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowOpenAnimationType {
    #[default]
    Fade,
    Zoom,
}

impl WindowOpenAnimationType {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "fade" => Some(Self::Fade),
            "zoom" => Some(Self::Zoom),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Zoom => "zoom",
        }
    }
}

/// Validated starting scale for an explicit whole-window zoom effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowOpenScale(f64);

impl WindowOpenScale {
    pub const DEFAULT: Self = Self(0.8);

    pub fn new(value: f64) -> Option<Self> {
        (value.is_finite() && (0.1..=1.0).contains(&value)).then_some(Self(value))
    }

    pub const fn value(self) -> f64 {
        self.0
    }
}

// Construction rejects non-finite values, so equality is reflexive.
impl Eq for WindowOpenScale {}

impl Default for WindowOpenScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// First-map animation settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowOpenAnimationSpec {
    animation: AnimationSpec,
    effect: WindowOpenAnimationType,
    initial_scale: WindowOpenScale,
}

impl WindowOpenAnimationSpec {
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

    pub const fn effect(self) -> WindowOpenAnimationType {
        self.effect
    }

    pub const fn initial_scale(self) -> WindowOpenScale {
        self.initial_scale
    }

    pub(crate) fn animation_mut(&mut self) -> &mut AnimationSpec {
        &mut self.animation
    }

    pub(crate) fn set_effect(&mut self, effect: WindowOpenAnimationType) {
        self.effect = effect;
    }

    pub(crate) fn set_initial_scale(&mut self, scale: WindowOpenScale) {
        self.initial_scale = scale;
    }
}

impl Default for WindowOpenAnimationSpec {
    fn default() -> Self {
        Self {
            animation: AnimationSpec::with_duration(200),
            effect: WindowOpenAnimationType::Fade,
            initial_scale: WindowOpenScale::DEFAULT,
        }
    }
}

/// Validated animation configuration captured independently of Lua.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnimationsConfig {
    enabled: bool,
    workspace_switch: WorkspaceAnimationSpec,
    window_open: WindowOpenAnimationSpec,
    window_move: AnimationSpec,
    window_resize: AnimationSpec,
    window_close: AnimationSpec,
}

impl AnimationsConfig {
    pub const fn enabled(self) -> bool {
        self.enabled
    }

    pub const fn workspace_switch(self) -> WorkspaceAnimationSpec {
        self.workspace_switch
    }

    pub const fn window_open(self) -> WindowOpenAnimationSpec {
        self.window_open
    }

    pub const fn window_move(self) -> AnimationSpec {
        self.window_move
    }

    pub const fn window_resize(self) -> AnimationSpec {
        self.window_resize
    }

    pub const fn window_close(self) -> AnimationSpec {
        self.window_close
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn workspace_switch_mut(&mut self) -> &mut WorkspaceAnimationSpec {
        &mut self.workspace_switch
    }

    pub(crate) fn window_open_mut(&mut self) -> &mut WindowOpenAnimationSpec {
        &mut self.window_open
    }

    pub(crate) fn window_move_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_move
    }

    pub(crate) fn window_resize_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_resize
    }

    pub(crate) fn window_close_mut(&mut self) -> &mut AnimationSpec {
        &mut self.window_close
    }
}

impl Default for AnimationsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            workspace_switch: WorkspaceAnimationSpec::default(),
            window_open: WindowOpenAnimationSpec::default(),
            window_move: AnimationSpec::with_duration(250),
            window_resize: AnimationSpec::with_duration(250),
            window_close: AnimationSpec::with_duration(200),
        }
    }
}
