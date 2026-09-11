pub(crate) mod lua;

use std::{collections::HashSet, sync::Arc};

const MONITOR_RULE_LIMIT: usize = 32;
const WORKSPACE_RULE_LIMIT: usize = 10;
pub const FRACTIONAL_SCALE_DENOMINATOR: u16 = 120;

/// Advertised physical mode requested for one connector
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonitorMode {
    width: u16,
    height: u16,
}

impl MonitorMode {
    /// Physical mode width in pixels
    pub fn width(self) -> u16 {
        self.width
    }

    /// Physical mode height in pixels
    pub fn height(self) -> u16 {
        self.height
    }
}

/// Refresh rate represented exactly in millihertz
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefreshRate(i32);

impl RefreshRate {
    /// Requested refresh in millihertz
    pub fn millihertz(self) -> i32 {
        self.0
    }
}

/// Output scale represented in fractional-scale protocol units of 1/120
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonitorScale(u16);

impl Default for MonitorScale {
    fn default() -> Self {
        Self(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

impl MonitorScale {
    /// Creates a validated scale from fractional-scale protocol units.
    pub fn from_units(units: u16) -> Option<Self> {
        let minimum = FRACTIONAL_SCALE_DENOMINATOR / 10;
        let maximum = FRACTIONAL_SCALE_DENOMINATOR * 16;
        (minimum..=maximum).contains(&units).then_some(Self(units))
    }

    /// Scale numerator over [`FRACTIONAL_SCALE_DENOMINATOR`]
    pub fn units(self) -> u16 {
        self.0
    }

    /// Scale as a floating-point value for Smithay protocol state
    pub fn as_f64(self) -> f64 {
        f64::from(self.0) / f64::from(FRACTIONAL_SCALE_DENOMINATOR)
    }
}

/// User-visible output transform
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
    /// Whether the transform swaps the physical width and height
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Rotate90 | Self::Rotate270 | Self::Flipped90 | Self::Flipped270
        )
    }
}

/// Configured variable-refresh policy for one output
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AdaptiveSyncMode {
    #[default]
    Disabled,
    Always,
    OnDemand,
}

/// RGB quantization range the connector sends to the monitor
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RgbRange {
    /// Let the driver choose: limited for CTA-861 video timings, full otherwise
    #[default]
    Auto,
    /// Always send full range, 0 through 255
    Full,
    /// Always send limited range, 16 through 235
    Limited,
}

/// Configured desired state for one connector name
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRule {
    name: String,
    position: Option<(i32, i32)>,
    mode: Option<MonitorMode>,
    refresh: Option<RefreshRate>,
    scale: Option<MonitorScale>,
    transform: Option<MonitorTransform>,
    enabled: Option<bool>,
    adaptive_sync: Option<AdaptiveSyncMode>,
    rgb_range: Option<RgbRange>,
}

impl MonitorRule {
    /// Creates a fully typed monitor rule.
    pub fn new(
        name: String,
        position: Option<(i32, i32)>,
        mode: Option<(u16, u16)>,
        refresh_millihertz: Option<i32>,
        scale_units: Option<u16>,
        transform: Option<MonitorTransform>,
        enabled: Option<bool>,
    ) -> Option<Self> {
        if name.is_empty()
            || (refresh_millihertz.is_some() && mode.is_none())
            || mode.is_some_and(|(width, height)| {
                width == 0 || height == 0 || width > 16_384 || height > 16_384
            })
            || refresh_millihertz.is_some_and(|refresh| !(1_000..=1_000_000).contains(&refresh))
        {
            return None;
        }
        let scale = match scale_units {
            Some(units) => Some(MonitorScale::from_units(units)?),
            None => None,
        };
        Some(Self {
            name,
            position,
            mode: mode.map(|(width, height)| MonitorMode { width, height }),
            refresh: refresh_millihertz.map(RefreshRate),
            scale,
            transform,
            enabled,
            adaptive_sync: None,
            rgb_range: None,
        })
    }

    /// Returns this validated rule with an explicit adaptive-sync request
    pub fn with_adaptive_sync(mut self, adaptive_sync: Option<AdaptiveSyncMode>) -> Self {
        self.adaptive_sync = adaptive_sync;
        self
    }

    /// Returns this validated rule with an explicit RGB range request
    pub fn with_rgb_range(mut self, rgb_range: Option<RgbRange>) -> Self {
        self.rgb_range = rgb_range;
        self
    }

    /// User-visible connector name matched by this rule
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Requested logical `(x, y)` position
    pub fn position(&self) -> Option<(i32, i32)> {
        self.position
    }

    /// Requested advertised physical mode, or backend policy when omitted
    pub fn mode(&self) -> Option<MonitorMode> {
        self.mode
    }

    /// Requested refresh, or backend policy when omitted
    pub fn refresh(&self) -> Option<RefreshRate> {
        self.refresh
    }

    /// Requested output scale, or scale 1 when omitted
    pub fn scale(&self) -> Option<MonitorScale> {
        self.scale
    }

    /// Requested output transform, or normal when omitted
    pub fn transform(&self) -> Option<MonitorTransform> {
        self.transform
    }

    /// Requested connector enablement, or enabled backend policy when omitted
    pub fn enabled(&self) -> Option<bool> {
        self.enabled
    }

    /// Requested variable-refresh policy, or fixed refresh when omitted.
    pub fn adaptive_sync(&self) -> Option<AdaptiveSyncMode> {
        self.adaptive_sync
    }

    /// Requested RGB quantization range, or the driver's automatic choice when omitted
    pub fn rgb_range(&self) -> Option<RgbRange> {
        self.rgb_range
    }
}

/// Fixed monitor home for one numbered workspace
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceRule {
    number: u8,
    monitor: String,
}

impl WorkspaceRule {
    fn new(number: u8, monitor: String) -> Self {
        Self { number, monitor }
    }

    /// Workspace number from 1 through 10
    pub fn number(&self) -> u8 {
        self.number
    }

    /// User-visible connector name used as this workspace's home
    pub fn monitor(&self) -> &str {
        &self.monitor
    }
}

#[derive(Default)]
pub(crate) struct OutputBuilder {
    monitors: Vec<MonitorRule>,
    workspaces: Vec<WorkspaceRule>,
    layer_monitors: HashSet<String>,
    layer_workspaces: HashSet<u8>,
}

impl OutputBuilder {
    pub(crate) fn push_monitor(&mut self, rule: MonitorRule) -> Result<(), String> {
        if rule.name.is_empty() {
            return Err("monitor name must not be empty".to_owned());
        }
        if !self.layer_monitors.insert(rule.name.clone()) {
            return Err(format!("duplicate monitor rule `{}`", rule.name));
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
        if rule.refresh.is_some() && rule.mode.is_none() {
            return Err("monitor refresh_hz requires a mode field".to_owned());
        }
        if let Some(existing) = self
            .monitors
            .iter_mut()
            .find(|existing| existing.name() == rule.name)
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
