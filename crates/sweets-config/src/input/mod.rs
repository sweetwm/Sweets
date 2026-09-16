pub(crate) mod lua;
mod settings;
mod value;

use std::sync::Arc;

pub use settings::InputSettings;
pub use value::{
    AccelProfile, AccelSpeed, ClickMethod, ScrollButton, ScrollFactor, ScrollMethod, TapButtonMap,
};

const INPUT_RULE_LIMIT: usize = 64;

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
