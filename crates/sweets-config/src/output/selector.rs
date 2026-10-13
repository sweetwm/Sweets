//! how a monitor rule names the output it applies to

use super::{DESCRIPTION_FIELD_LIMIT, MonitorRule};

/// the identity one connected output presents to monitor-rule resolution
#[derive(Clone, Copy, Debug)]
pub struct MonitorIdentity<'a> {
    /// the connector name, like DP-1
    pub connector: &'a str,
    /// the monitor's PNP manufacturer code, absent without a readable EDID
    pub make: Option<&'a str>,
    /// the monitor's product name
    pub model: Option<&'a str>,
    /// the monitor's serial
    pub serial: Option<&'a str>,
}

/// the EDID fields a description rule names, every one present must match
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct MonitorDescription {
    make: Option<String>,
    model: Option<String>,
    serial: Option<String>,
}

impl MonitorDescription {
    /// creates a description, rejecting one that names nothing or names a field
    /// longer than any monitor reports
    pub fn new(
        make: Option<String>,
        model: Option<String>,
        serial: Option<String>,
    ) -> Option<Self> {
        let description = Self {
            make,
            model,
            serial,
        };
        let sane = |field: &Option<String>| {
            field
                .as_ref()
                .is_none_or(|value| !value.is_empty() && value.len() <= DESCRIPTION_FIELD_LIMIT)
        };
        let named = description.make.is_some()
            || description.model.is_some()
            || description.serial.is_some();
        let bounded =
            sane(&description.make) && sane(&description.model) && sane(&description.serial);
        (named && bounded).then_some(description)
    }

    /// requested manufacturer code
    pub fn make(&self) -> Option<&str> {
        self.make.as_deref()
    }

    /// requested product name
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    /// requested serial
    pub fn serial(&self) -> Option<&str> {
        self.serial.as_deref()
    }

    /// the field names this description constrains, for the resolution log
    pub fn named_fields(&self) -> Vec<&'static str> {
        [
            self.make.as_ref().map(|_| "make"),
            self.model.as_ref().map(|_| "model"),
            self.serial.as_ref().map(|_| "serial"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn matches(&self, identity: &MonitorIdentity<'_>) -> bool {
        // an absent EDID field can never satisfy a rule that names it, which is
        // what keeps a description rule off a nested or headless output
        let field = |wanted: Option<&String>, actual: Option<&str>| {
            wanted.is_none_or(|wanted| actual == Some(wanted.as_str()))
        };
        field(self.make.as_ref(), identity.make)
            && field(self.model.as_ref(), identity.model)
            && field(self.serial.as_ref(), identity.serial)
    }
}

/// how a monitor rule names the output it applies to
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum MonitorSelector {
    /// one connector name, matched exactly
    Connector(String),
    /// the monitor's own identity, so a rule survives moving between ports
    Description(MonitorDescription),
    /// an output no connector or description rule selected
    Fallback,
}

impl MonitorSelector {
    /// bytes retained by a rule using this selector
    pub fn owned_bytes(&self) -> usize {
        match self {
            Self::Connector(name) => name.len(),
            Self::Description(description) => [
                description.make.as_ref(),
                description.model.as_ref(),
                description.serial.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(String::len)
            .sum(),
            Self::Fallback => 0,
        }
    }

    /// whether this selector names identity
    pub fn matches(&self, identity: &MonitorIdentity<'_>) -> bool {
        match self {
            Self::Connector(name) => name == identity.connector,
            Self::Description(description) => description.matches(identity),
            Self::Fallback => false,
        }
    }

    /// the connector this selector names outright, if it names one
    pub fn connector(&self) -> Option<&str> {
        match self {
            Self::Connector(name) => Some(name),
            Self::Description(_) | Self::Fallback => None,
        }
    }
}

/// Resolves the first available choice, breaking description ties by connector name.
pub fn resolve_monitor_preference<'a>(
    selectors: &[MonitorSelector],
    outputs: impl Iterator<Item = MonitorIdentity<'a>> + Clone,
) -> Option<&'a str> {
    selectors.iter().find_map(|selector| {
        outputs
            .clone()
            .filter(|output| selector.matches(output))
            .map(|output| output.connector)
            .min()
    })
}

/// picks the rule that applies to identity
pub fn applicable_monitor_rule<'a>(
    rules: &'a [MonitorRule],
    identity: &MonitorIdentity<'_>,
) -> Option<&'a MonitorRule> {
    rules
        .iter()
        .find(|rule| rule.selector().connector() == Some(identity.connector))
        .or_else(|| rules.iter().find(|rule| rule.selector().matches(identity)))
        .or_else(|| {
            rules
                .iter()
                .find(|rule| matches!(rule.selector(), MonitorSelector::Fallback))
        })
}
