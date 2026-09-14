pub(crate) mod lua;

use std::sync::Arc;

const INPUT_RULE_LIMIT: usize = 64;

/// pointer acceleration speed validated to libinput's normalized range
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccelSpeed(u64);

impl AccelSpeed {
    /// smallest accepted acceleration speed
    pub const MIN: f64 = -1.0;
    /// largest accepted acceleration speed
    pub const MAX: f64 = 1.0;

    pub(crate) fn new(value: f64) -> Option<Self> {
        if !value.is_finite() || !(Self::MIN..=Self::MAX).contains(&value) {
            return None;
        }
        let value = if value == 0.0 { 0.0 } else { value };
        Some(Self(value.to_bits()))
    }

    /// returns the normalized libinput acceleration speed
    pub fn as_f64(self) -> f64 {
        f64::from_bits(self.0)
    }
}

/// libinput pointer acceleration profile
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccelProfile {
    Adaptive,
    Flat,
}

/// optional settings overlaid by matching input rules
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputSettings {
    tap: Option<bool>,
    tap_drag: Option<bool>,
    tap_drag_lock: Option<bool>,
    natural_scroll: Option<bool>,
    left_handed: Option<bool>,
    middle_emulation: Option<bool>,
    disable_while_typing: Option<bool>,
    accel_speed: Option<AccelSpeed>,
    accel_profile: Option<AccelProfile>,
}

impl InputSettings {
    pub fn tap(self) -> Option<bool> {
        self.tap
    }

    pub fn tap_drag(self) -> Option<bool> {
        self.tap_drag
    }

    pub fn tap_drag_lock(self) -> Option<bool> {
        self.tap_drag_lock
    }

    pub fn natural_scroll(self) -> Option<bool> {
        self.natural_scroll
    }

    pub fn left_handed(self) -> Option<bool> {
        self.left_handed
    }

    pub fn middle_emulation(self) -> Option<bool> {
        self.middle_emulation
    }

    pub fn disable_while_typing(self) -> Option<bool> {
        self.disable_while_typing
    }

    pub fn accel_speed(self) -> Option<AccelSpeed> {
        self.accel_speed
    }

    pub fn accel_profile(self) -> Option<AccelProfile> {
        self.accel_profile
    }

    pub(crate) fn overlay(&mut self, overlay: Self) {
        macro_rules! replace_some {
            ($field:ident) => {
                if overlay.$field.is_some() {
                    self.$field = overlay.$field;
                }
            };
        }
        replace_some!(tap);
        replace_some!(tap_drag);
        replace_some!(tap_drag_lock);
        replace_some!(natural_scroll);
        replace_some!(left_handed);
        replace_some!(middle_emulation);
        replace_some!(disable_while_typing);
        replace_some!(accel_speed);
        replace_some!(accel_profile);
    }

    pub(crate) fn set_tap(&mut self, value: bool) {
        self.tap = Some(value);
    }

    pub(crate) fn set_tap_drag(&mut self, value: bool) {
        self.tap_drag = Some(value);
    }

    pub(crate) fn set_tap_drag_lock(&mut self, value: bool) {
        self.tap_drag_lock = Some(value);
    }

    pub(crate) fn set_natural_scroll(&mut self, value: bool) {
        self.natural_scroll = Some(value);
    }

    pub(crate) fn set_left_handed(&mut self, value: bool) {
        self.left_handed = Some(value);
    }

    pub(crate) fn set_middle_emulation(&mut self, value: bool) {
        self.middle_emulation = Some(value);
    }

    pub(crate) fn set_disable_while_typing(&mut self, value: bool) {
        self.disable_while_typing = Some(value);
    }

    pub(crate) fn set_accel_speed(&mut self, value: AccelSpeed) {
        self.accel_speed = Some(value);
    }

    pub(crate) fn set_accel_profile(&mut self, value: AccelProfile) {
        self.accel_profile = Some(value);
    }
}

/// selector attached to an ordered input rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InputSelector {
    Pointer,
    Touchpad,
    Mouse,
    Name(String),
}

impl InputSelector {
    /// canonical user-facing selector text.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Pointer => "pointer",
            Self::Touchpad => "touchpad",
            Self::Mouse => "mouse",
            Self::Name(name) => name,
        }
    }

    fn matches(&self, name: &str, pointer: bool, touchpad: bool) -> bool {
        match self {
            Self::Pointer => pointer,
            Self::Touchpad => pointer && touchpad,
            Self::Mouse => pointer && !touchpad,
            Self::Name(selector) => {
                let selector = selector.strip_prefix("name:").unwrap_or(selector);
                name.to_lowercase().contains(&selector.to_lowercase())
            }
        }
    }
}

/// one ordered selector and settings overlay
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InputRule {
    selector: InputSelector,
    settings: InputSettings,
}

impl InputRule {
    pub(crate) fn new(selector: InputSelector, settings: InputSettings) -> Self {
        Self { selector, settings }
    }

    pub fn selector(&self) -> &InputSelector {
        &self.selector
    }

    pub fn settings(&self) -> InputSettings {
        self.settings
    }
}

/// global input defaults plus ordered device-selector overlays
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InputConfig {
    global: InputSettings,
    rules: Arc<[InputRule]>,
}

impl InputConfig {
    pub fn global(&self) -> InputSettings {
        self.global
    }

    pub fn rules(&self) -> &[InputRule] {
        &self.rules
    }

    /// resolves all matching rules in declaration order for one device
    pub fn resolve(&self, name: &str, pointer: bool, touchpad: bool) -> ResolvedInputConfig {
        let mut settings = self.global;
        let mut selectors = Vec::new();
        for rule in self.rules.iter() {
            if rule.selector.matches(name, pointer, touchpad) {
                settings.overlay(rule.settings);
                selectors.push(rule.selector.clone());
            }
        }
        ResolvedInputConfig {
            settings,
            matched_selectors: selectors.into(),
        }
    }
}

/// resolved settings and the selectors that contributed to them
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedInputConfig {
    settings: InputSettings,
    matched_selectors: Arc<[InputSelector]>,
}

impl ResolvedInputConfig {
    pub fn settings(&self) -> InputSettings {
        self.settings
    }

    pub fn matched_selectors(&self) -> &[InputSelector] {
        &self.matched_selectors
    }
}

#[derive(Default)]
pub(crate) struct InputBuilder {
    global: InputSettings,
    global_seen: bool,
    rules: Vec<InputRule>,
}

impl InputBuilder {
    pub(crate) fn push_global(&mut self, settings: InputSettings) -> Result<(), String> {
        if self.global_seen {
            return Err("duplicate global input block".to_owned());
        }
        self.global_seen = true;
        self.global.overlay(settings);
        Ok(())
    }

    pub(crate) fn push_rule(&mut self, rule: InputRule) -> Result<(), String> {
        if self.rules.len() == INPUT_RULE_LIMIT {
            return Err(format!("input rule count exceeds {INPUT_RULE_LIMIT}"));
        }
        self.rules.push(rule);
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.global_seen = false;
    }

    pub(crate) fn finish(self) -> InputConfig {
        InputConfig {
            global: self.global,
            rules: self.rules.into(),
        }
    }
}
