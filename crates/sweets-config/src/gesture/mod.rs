use std::sync::Arc;

use crate::{BindingAction, BindingModifiers};

pub(crate) mod lua;

/// maximum swipe declarations retained by one configuration
pub const GESTURE_LIMIT: usize = 64;

/// direction a swipe declaration accepts after the sequence locks
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GestureDirection {
    Horizontal,
    Vertical,
    Left,
    Right,
    Up,
    Down,
}

impl GestureDirection {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("horizontal") {
            Some(Self::Horizontal)
        } else if name.eq_ignore_ascii_case("vertical") {
            Some(Self::Vertical)
        } else if name.eq_ignore_ascii_case("left") {
            Some(Self::Left)
        } else if name.eq_ignore_ascii_case("right") {
            Some(Self::Right)
        } else if name.eq_ignore_ascii_case("up") {
            Some(Self::Up)
        } else if name.eq_ignore_ascii_case("down") {
            Some(Self::Down)
        } else {
            None
        }
    }

    /// whether this declaration accepts the resolved cardinal direction
    pub const fn matches(self, direction: Self) -> bool {
        match self {
            Self::Horizontal => matches!(direction, Self::Left | Self::Right),
            Self::Vertical => matches!(direction, Self::Up | Self::Down),
            _ => self as u8 == direction as u8,
        }
    }

    pub const fn is_axis(self) -> bool {
        matches!(self, Self::Horizontal | Self::Vertical)
    }
}

/// action one owned swipe drives or fires
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GestureAction {
    Workspace,
    ScrollStrip,
    Overview,
    Discrete(BindingAction),
}

/// one fully resolved declaration
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GestureBinding {
    fingers: u8,
    direction: GestureDirection,
    modifiers: BindingModifiers,
    action: GestureAction,
}

impl GestureBinding {
    pub(crate) const fn new(
        fingers: u8,
        direction: GestureDirection,
        modifiers: BindingModifiers,
        action: GestureAction,
    ) -> Self {
        Self {
            fingers,
            direction,
            modifiers,
            action,
        }
    }

    pub const fn fingers(&self) -> u8 {
        self.fingers
    }

    pub const fn direction(&self) -> GestureDirection {
        self.direction
    }

    pub const fn modifiers(&self) -> BindingModifiers {
        self.modifiers
    }

    pub const fn action(&self) -> &GestureAction {
        &self.action
    }
}

/// shared swipe recognition settings, stored without floating point ambiguity
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GestureSettings {
    swipe_distance: u16,
    cancel_ratio: u16,
    min_speed_to_force: u16,
    natural: bool,
}

impl GestureSettings {
    pub const DEFAULT_SWIPE_DISTANCE: u16 = 300;
    pub const MIN_SWIPE_DISTANCE: u16 = 50;
    pub const MAX_SWIPE_DISTANCE: u16 = 2_000;
    pub const DEFAULT_CANCEL_RATIO: f64 = 0.5;
    pub const MAX_MIN_SPEED_TO_FORCE: u16 = 100;
    const RATIO_SCALE: f64 = 10_000.0;

    pub const fn swipe_distance(self) -> f64 {
        self.swipe_distance as f64
    }

    pub fn cancel_ratio(self) -> f64 {
        f64::from(self.cancel_ratio) / Self::RATIO_SCALE
    }

    pub const fn min_speed_to_force(self) -> f64 {
        self.min_speed_to_force as f64
    }

    pub const fn natural(self) -> bool {
        self.natural
    }

    pub(crate) fn set_swipe_distance(&mut self, distance: u16) {
        self.swipe_distance = distance;
    }

    pub(crate) fn set_cancel_ratio(&mut self, ratio: f64) {
        self.cancel_ratio = (ratio * Self::RATIO_SCALE).round() as u16;
    }

    pub(crate) fn set_min_speed_to_force(&mut self, speed: u16) {
        self.min_speed_to_force = speed;
    }

    pub(crate) fn set_natural(&mut self, natural: bool) {
        self.natural = natural;
    }
}

impl Default for GestureSettings {
    fn default() -> Self {
        Self {
            swipe_distance: Self::DEFAULT_SWIPE_DISTANCE,
            cancel_ratio: (Self::DEFAULT_CANCEL_RATIO * Self::RATIO_SCALE) as u16,
            min_speed_to_force: 30,
            natural: true,
        }
    }
}

/// complete immutable gesture policy
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GestureConfig {
    settings: GestureSettings,
    bindings: Arc<[GestureBinding]>,
}

impl GestureConfig {
    pub const fn settings(&self) -> GestureSettings {
        self.settings
    }

    pub fn bindings(&self) -> &[GestureBinding] {
        &self.bindings
    }

    pub(crate) fn new(settings: GestureSettings, bindings: Vec<GestureBinding>) -> Self {
        Self {
            settings,
            bindings: bindings.into(),
        }
    }
}

impl Default for GestureConfig {
    fn default() -> Self {
        Self::new(GestureSettings::default(), Vec::new())
    }
}
