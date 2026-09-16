pub(crate) mod lua;
mod selector;

pub use selector::{MonitorDescription, MonitorIdentity, MonitorSelector, applicable_monitor_rule};

use std::{collections::HashSet, sync::Arc};

const MONITOR_RULE_LIMIT: usize = 32;
const MODE_DIMENSION_MAX: u16 = 16_384;
/// bounds one description field, which a monitor rather than Sweets supplies
const DESCRIPTION_FIELD_LIMIT: usize = 128;
const WORKSPACE_RULE_LIMIT: usize = 10;
pub const FRACTIONAL_SCALE_DENOMINATOR: u16 = 120;

/// advertised physical mode requested for one connector
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonitorMode {
    width: u16,
    height: u16,
}

impl MonitorMode {
    /// creates a mode inside the advertised dimension bounds
    pub fn new(width: u16, height: u16) -> Option<Self> {
        let sane = |value: u16| (1..=MODE_DIMENSION_MAX).contains(&value);
        (sane(width) && sane(height)).then_some(Self { width, height })
    }

    /// physical mode width in pixels
    pub fn width(self) -> u16 {
        self.width
    }

    /// physical mode height in pixels
    pub fn height(self) -> u16 {
        self.height
    }
}

/// which advertised mode a monitor rule asks the backend to select
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum MonitorModeRequest {
    /// the mode the monitor itself flags preferred, built-in behavior
    #[default]
    Preferred,
    /// the largest mode, whatever the monitor prefers
    Highest,
    /// the highest refresh the monitor advertises, then its largest mode there
    HighestRefresh,
    /// exactly this size, leaving refresh to refresh_hz or backend policy
    Exact(MonitorMode),
}

impl MonitorModeRequest {
    /// the size this request pins, or None when it ranks the whole mode list
    pub fn exact(self) -> Option<MonitorMode> {
        match self {
            Self::Exact(mode) => Some(mode),
            _ => None,
        }
    }
}

/// refresh rate represented exactly in millihertz
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefreshRate(i32);

impl RefreshRate {
    /// requested refresh in millihertz
    pub fn millihertz(self) -> i32 {
        self.0
    }
}

/// output scale represented in fractional-scale protocol units of 1/120
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonitorScale(u16);

impl Default for MonitorScale {
    fn default() -> Self {
        Self(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

impl MonitorScale {
    /// creates a validated scale from fractional-scale protocol units.
    pub fn from_units(units: u16) -> Option<Self> {
        let minimum = FRACTIONAL_SCALE_DENOMINATOR / 10;
        let maximum = FRACTIONAL_SCALE_DENOMINATOR * 16;
        (minimum..=maximum).contains(&units).then_some(Self(units))
    }

    /// scale numerator over [`FRACTIONAL_SCALE_DENOMINATOR`]
    pub fn units(self) -> u16 {
        self.0
    }

    /// scale as a floating-point value for Smithay protocol state
    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / f64::from(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

/// user-visible output transform
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MonitorTransform {
    #[default]
    Normal,
    Rotate90,
    Rotate180,
    Rotate270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl MonitorTransform {
    /// whether the transform swaps the physical width and height
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rotate90 | Self::Rotate270 | Self::Flipped90 | Self::Flipped270
        )
    }
}

/// configured variable-refresh policy for one output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AdaptiveSyncMode {
    #[default]
    Disabled,
    Always,
    OnDemand,
}

/// rGB quantization range the connector sends to the monitor
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RgbRange {
    /// let the driver choose: limited for CTA-861 video timings, full otherwise
    #[default]
    Auto,
    /// always send full range, 0 through 255
    Full,
    /// always send limited range, 16 through 235
    Limited,
}

/// configured desired state for one connector name
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRule {
    selector: MonitorSelector,
    position: Option<(i32, i32)>,
    mode: Option<MonitorModeRequest>,
    refresh: Option<RefreshRate>,
    scale: Option<MonitorScale>,
    transform: Option<MonitorTransform>,
    enabled: Option<bool>,
    adaptive_sync: Option<AdaptiveSyncMode>,
    rgb_range: Option<RgbRange>,
}

impl MonitorRule {
    /// creates a fully typed monitor rule for one connector name
    pub fn new(
        name: String,
        position: Option<(i32, i32)>,
        mode: Option<(u16, u16)>,
        refresh_millihertz: Option<i32>,
        scale_units: Option<u16>,
        transform: Option<MonitorTransform>,
        enabled: Option<bool>,
    ) -> Option<Self> {
        let mode = match mode {
            Some((width, height)) => {
                Some(MonitorModeRequest::Exact(MonitorMode::new(width, height)?))
            }
            None => None,
        };
        Self::with_selector(
            MonitorSelector::Connector(name),
            position,
            mode,
            refresh_millihertz,
            scale_units,
            transform,
            enabled,
        )
    }

    /// creates a fully typed monitor rule for any selector
    pub fn with_selector(
        selector: MonitorSelector,
        position: Option<(i32, i32)>,
        mode: Option<MonitorModeRequest>,
        refresh_millihertz: Option<i32>,
        scale_units: Option<u16>,
        transform: Option<MonitorTransform>,
        enabled: Option<bool>,
    ) -> Option<Self> {
        // a refresh only means something beside an exact size: the two mode
        // keywords that rank by refresh would contradict it
        if selector.connector().is_some_and(str::is_empty)
            || (refresh_millihertz.is_some() && mode.and_then(MonitorModeRequest::exact).is_none())
            || refresh_millihertz.is_some_and(|refresh| !(1_000..=1_000_000).contains(&refresh))
        {
            return None;
        }
        let scale = match scale_units {
            Some(units) => Some(MonitorScale::from_units(units)?),
            None => None,
        };
        Some(Self {
            selector,
            position,
            mode,
            refresh: refresh_millihertz.map(RefreshRate),
            scale,
            transform,
            enabled,
            adaptive_sync: None,
            rgb_range: None,
        })
    }

    /// returns this rule rewritten to name the connector it resolved to.
    pub fn resolved_to(&self, connector: &str) -> Self {
        Self {
            selector: MonitorSelector::Connector(connector.to_owned()),
            ..self.clone()
        }
    }

    /// returns this validated rule with an explicit adaptive-sync request
    pub fn with_adaptive_sync(mut self, adaptive_sync: Option<AdaptiveSyncMode>) -> Self {
        self.adaptive_sync = adaptive_sync;
        self
    }

    /// returns this validated rule with an explicit RGB range request
    pub fn with_rgb_range(mut self, rgb_range: Option<RgbRange>) -> Self {
        self.rgb_range = rgb_range;
        self
    }

    /// how this rule names the output it applies to
    pub fn selector(&self) -> &MonitorSelector {
        &self.selector
    }

    /// the connector this rule names outright, absent for a description rule
    pub fn connector(&self) -> Option<&str> {
        self.selector.connector()
    }

    /// requested logical `(x, y)` position
    pub fn position(&self) -> Option<(i32, i32)> {
        self.position
    }

    /// requested advertised physical mode, or backend policy when omitted
    pub fn mode(&self) -> Option<MonitorModeRequest> {
        self.mode
    }

    /// requested refresh, or backend policy when omitted
    pub fn refresh(&self) -> Option<RefreshRate> {
        self.refresh
    }

    /// requested output scale, or scale 1 when omitted
    pub fn scale(&self) -> Option<MonitorScale> {
        self.scale
    }

    /// requested output transform, or normal when omitted
    pub fn transform(&self) -> Option<MonitorTransform> {
        self.transform
    }

    /// requested connector enablement, or enabled backend policy when omitted
    pub fn enabled(&self) -> Option<bool> {
        self.enabled
    }

    /// requested variable-refresh policy, or fixed refresh when omitted.
    pub fn adaptive_sync(&self) -> Option<AdaptiveSyncMode> {
        self.adaptive_sync
    }

    /// requested RGB quantization range, or the driver's automatic choice when omitted
    pub fn rgb_range(&self) -> Option<RgbRange> {
        self.rgb_range
    }
}

/// fixed monitor home for one numbered workspace
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceRule {
    number: u8,
    monitor: String,
}

impl WorkspaceRule {
    fn new(number: u8, monitor: String) -> Self {
        Self { number, monitor }
    }

    /// workspace number from 1 through 10
    pub fn number(&self) -> u8 {
        self.number
    }

    /// user-visible connector name used as this workspace's home
    pub fn monitor(&self) -> &str {
        &self.monitor
    }
}

/// names a selector the way the user wrote it, for a diagnostic
fn describe(selector: &MonitorSelector) -> String {
    match selector {
        MonitorSelector::Connector(name) => name.clone(),
        MonitorSelector::Description(description) => {
            let field = |label: &str, value: Option<&str>| {
                value.map(|value| format!("{label} = \"{value}\""))
            };
            [
                field("make", description.make()),
                field("model", description.model()),
                field("serial", description.serial()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
        }
    }
}

#[derive(Default)]
pub(crate) struct OutputBuilder {
    monitors: Vec<MonitorRule>,
    workspaces: Vec<WorkspaceRule>,
    layer_monitors: HashSet<MonitorSelector>,
    layer_workspaces: HashSet<u8>,
}

impl OutputBuilder {
    pub(crate) fn push_monitor(&mut self, rule: MonitorRule) -> Result<(), String> {
        if rule.selector.connector().is_some_and(str::is_empty) {
            return Err("monitor name must not be empty".to_owned());
        }
        if !self.layer_monitors.insert(rule.selector.clone()) {
            return Err(format!(
                "duplicate monitor rule `{}`",
                describe(&rule.selector)
            ));
        }
        if rule.position.is_none()
            && rule.mode.is_none()
            && rule.refresh.is_none()
            && rule.scale.is_none()
            && rule.transform.is_none()
            && rule.enabled.is_none()
            && rule.adaptive_sync.is_none()
            && rule.rgb_range.is_none()
        {
            return Err("monitor rule requires at least one field".to_owned());
        }
        if rule.refresh.is_some() && rule.mode.and_then(MonitorModeRequest::exact).is_none() {
            return Err("monitor refresh_hz requires an explicit mode size".to_owned());
        }
        if let Some(existing) = self
            .monitors
            .iter_mut()
            .find(|existing| existing.selector() == &rule.selector)
        {
            *existing = rule;
            return Ok(());
        }
        if self.monitors.len() == MONITOR_RULE_LIMIT {
            return Err(format!("monitor rule count exceeds {MONITOR_RULE_LIMIT}"));
        }
        self.monitors.push(rule);
        Ok(())
    }

    pub(crate) fn push_workspace(&mut self, number: u8, monitor: String) -> Result<(), String> {
        if monitor.is_empty() {
            return Err("workspace monitor name must not be empty".to_owned());
        }
        if !self.layer_workspaces.insert(number) {
            return Err(format!("duplicate workspace rule `{number}`"));
        }
        if let Some(existing) = self
            .workspaces
            .iter_mut()
            .find(|rule| rule.number() == number)
        {
            *existing = WorkspaceRule::new(number, monitor);
            return Ok(());
        }
        if self.workspaces.len() == WORKSPACE_RULE_LIMIT {
            return Err(format!(
                "workspace rule count exceeds {WORKSPACE_RULE_LIMIT}"
            ));
        }
        self.workspaces.push(WorkspaceRule::new(number, monitor));
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.layer_monitors.clear();
        self.layer_workspaces.clear();
    }

    pub(crate) fn finish(self) -> (Arc<[MonitorRule]>, Arc<[WorkspaceRule]>) {
        (self.monitors.into(), self.workspaces.into())
    }
}
