pub(crate) mod lua;
mod render_time;
mod request;
pub use render_time::MaxRenderTime;
mod selector;

pub use request::{
    AdaptiveSyncMode, MonitorAlignment, MonitorMode, MonitorModeRequest, MonitorPosition,
    MonitorScale, MonitorScaleRequest, MonitorTransform, RefreshRate, RgbRange, SdrBrightness,
};
pub use selector::{
    MonitorDescription, MonitorIdentity, MonitorSelector, applicable_monitor_rule,
    resolve_monitor_preference,
};

use std::{collections::HashSet, sync::Arc};

use crate::origin::Origin;

const MONITOR_RULE_LIMIT: usize = 32;
const MODE_DIMENSION_MAX: u16 = 16_384;
/// bounds one description field, which a monitor rather than Sweets supplies
const DESCRIPTION_FIELD_LIMIT: usize = 128;
const WORKSPACE_RULE_LIMIT: usize = 10;
pub const FRACTIONAL_SCALE_DENOMINATOR: u16 = 120;

/// configured desired state for one connector name
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRule {
    selector: MonitorSelector,
    position: Option<MonitorPosition>,
    mode: Option<MonitorModeRequest>,
    refresh: Option<RefreshRate>,
    scale: Option<MonitorScaleRequest>,
    transform: Option<MonitorTransform>,
    enabled: Option<bool>,
    adaptive_sync: Option<AdaptiveSyncMode>,
    allow_tearing: Option<bool>,
    max_render_time: Option<MaxRenderTime>,
    rgb_range: Option<RgbRange>,
    hdr: Option<bool>,
    sdr_brightness: Option<SdrBrightness>,
    background: Option<crate::Background>,
    focus_at_startup: bool,
    style: crate::StyleOverride,
    scrolling: crate::ScrollingOverride,
    struts: Option<crate::Edges>,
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
        // the output-management protocol can only ever ask for a fixed scale
        let scale = match scale_units {
            Some(units) => Some(MonitorScaleRequest::Fixed(MonitorScale::from_units(units)?)),
            None => None,
        };
        Self::with_selector(
            MonitorSelector::Connector(name),
            position.map(MonitorPosition::Absolute),
            mode,
            refresh_millihertz,
            scale,
            transform,
            enabled,
        )
    }

    /// creates a fully typed monitor rule for any selector
    pub fn with_selector(
        selector: MonitorSelector,
        position: Option<MonitorPosition>,
        mode: Option<MonitorModeRequest>,
        refresh_millihertz: Option<i32>,
        scale: Option<MonitorScaleRequest>,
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
        Some(Self {
            selector,
            position,
            mode,
            refresh: refresh_millihertz.map(RefreshRate::from_millihertz),
            scale,
            transform,
            enabled,
            adaptive_sync: None,
            allow_tearing: None,
            max_render_time: None,
            rgb_range: None,
            hdr: None,
            sdr_brightness: None,
            background: None,
            focus_at_startup: false,
            style: crate::StyleOverride::default(),
            scrolling: crate::ScrollingOverride::default(),
            struts: None,
        })
    }

    /// returns this rule rewritten to name the connector it resolved to.
    pub fn resolved_to(&self, connector: &str) -> Self {
        Self {
            selector: MonitorSelector::Connector(connector.to_owned()),
            ..self.clone()
        }
    }

    /// returns this output to automatic placement
    pub fn clear_position(&mut self) {
        self.position = None;
    }

    /// returns this output to the backend's choice of mode and refresh rate
    pub fn clear_mode(&mut self) {
        self.mode = None;
        self.refresh = None;
    }

    /// returns this output to the backend's choice of refresh rate
    pub fn clear_refresh(&mut self) {
        self.refresh = None;
    }

    /// returns this validated rule with an explicit adaptive-sync request
    pub fn with_adaptive_sync(mut self, adaptive_sync: Option<AdaptiveSyncMode>) -> Self {
        self.adaptive_sync = adaptive_sync;
        self
    }

    /// returns this rule with explicit permission for fullscreen tearing
    pub fn with_allow_tearing(mut self, allow: Option<bool>) -> Self {
        self.allow_tearing = allow;
        self
    }

    /// explicit fullscreen tearing permission
    pub fn allow_tearing(&self) -> Option<bool> {
        self.allow_tearing
    }

    /// returns this rule with a native render budget
    pub fn with_max_render_time(mut self, budget: Option<MaxRenderTime>) -> Self {
        self.max_render_time = budget;
        self
    }

    pub fn max_render_time(&self) -> Option<MaxRenderTime> {
        self.max_render_time
    }

    /// returns this validated rule with an explicit RGB range request
    pub fn with_rgb_range(mut self, rgb_range: Option<RgbRange>) -> Self {
        self.rgb_range = rgb_range;
        self
    }

    /// returns this validated rule with an explicit HDR request
    pub fn with_hdr(mut self, hdr: Option<bool>) -> Self {
        self.hdr = hdr;
        self
    }

    /// returns this validated rule with an explicit HDR reference white
    pub fn with_sdr_brightness(mut self, sdr_brightness: Option<SdrBrightness>) -> Self {
        self.sdr_brightness = sdr_brightness;
        self
    }

    /// returns this validated rule with an explicit background and startup focus
    pub fn with_presentation(
        mut self,
        background: Option<crate::Background>,
        focus_at_startup: bool,
    ) -> Self {
        self.background = background;
        self.focus_at_startup = focus_at_startup;
        self
    }

    /// returns this validated rule with this output's layout overrides
    pub fn with_layout(
        mut self,
        style: crate::StyleOverride,
        struts: Option<crate::Edges>,
        scrolling: crate::ScrollingOverride,
    ) -> Self {
        self.style = style;
        self.scrolling = scrolling;
        self.struts = struts;
        self
    }

    /// the appearance this output overrides over the global values
    pub fn style(&self) -> crate::StyleOverride {
        self.style
    }

    pub fn scrolling(&self) -> crate::ScrollingOverride {
        self.scrolling
    }

    /// this output's reserved margin, replacing layout.struts when present
    pub fn struts(&self) -> Option<crate::Edges> {
        self.struts
    }

    /// this output's complete paint, or general.background when omitted
    pub fn background(&self) -> Option<&crate::Background> {
        self.background.as_ref()
    }

    /// whether this output should hold the initial selection
    pub fn focus_at_startup(&self) -> bool {
        self.focus_at_startup
    }

    /// how this rule names the output it applies to
    pub fn selector(&self) -> &MonitorSelector {
        &self.selector
    }

    /// the connector this rule names outright, absent for a description rule
    pub fn connector(&self) -> Option<&str> {
        self.selector.connector()
    }

    /// Requested absolute or relative logical placement.
    pub fn position(&self) -> Option<&MonitorPosition> {
        self.position.as_ref()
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
    pub fn scale(&self) -> Option<MonitorScaleRequest> {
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

    /// requested HDR10 signalling, or SDR when omitted
    pub fn hdr(&self) -> Option<bool> {
        self.hdr
    }

    /// requested HDR reference white, or the default when omitted
    pub fn sdr_brightness(&self) -> Option<SdrBrightness> {
        self.sdr_brightness
    }
}

/// Layout defaults declared by a numbered workspace.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkspaceLayoutOverride {
    pub layout: Option<crate::LayoutKind>,
    pub master_percent: Option<u8>,
    pub master_count: Option<crate::MasterCount>,
    pub master_position: Option<crate::MasterPosition>,
    pub direction: Option<crate::StripDirectionPreference>,
    pub scrolling: crate::ScrollingOverride,
}

/// what one numbered workspace declares: a monitor home, a layout, overrides
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkspaceRule {
    number: u8,
    name: Option<String>,
    monitors: Vec<MonitorSelector>,
    layout: WorkspaceLayoutOverride,
    open_as_floating: Option<bool>,
    style: crate::StyleOverride,
}

impl WorkspaceRule {
    pub(crate) fn new(
        number: u8,
        name: Option<String>,
        monitors: Vec<MonitorSelector>,
        layout: WorkspaceLayoutOverride,
        open_as_floating: Option<bool>,
        style: crate::StyleOverride,
    ) -> Self {
        Self {
            number,
            name,
            monitors,
            layout,
            open_as_floating,
            style,
        }
    }

    /// workspace number from 1 through 10
    pub fn number(&self) -> u8 {
        self.number
    }

    /// optional label published to panels, shared by every instance of this number
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Ordered monitor choices; an empty slice leaves the workspace unpinned.
    pub fn monitors(&self) -> &[MonitorSelector] {
        &self.monitors
    }

    /// the layout this workspace starts in, or layout.default when omitted
    pub fn layout(&self) -> Option<crate::LayoutKind> {
        self.layout.layout
    }

    /// Layout settings that override the global defaults for this number.
    pub fn layout_settings(&self) -> WorkspaceLayoutOverride {
        self.layout
    }

    /// whether new ordinary windows on this numbered workspace default to floating
    pub fn open_as_floating(&self) -> Option<bool> {
        self.open_as_floating
    }

    /// the appearance this workspace overrides over its output's values
    pub fn style(&self) -> crate::StyleOverride {
        self.style
    }
}

/// names a selector the way the user wrote it, for a diagnostic
pub(crate) fn describe(selector: &MonitorSelector) -> String {
    match selector {
        MonitorSelector::Connector(name) => name.clone(),
        MonitorSelector::Fallback => "*".to_owned(),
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
    monitors: Vec<(MonitorRule, Origin)>,
    workspaces: Vec<WorkspaceRule>,
    layer_monitors: HashSet<MonitorSelector>,
    layer_workspaces: HashSet<u8>,
}

impl OutputBuilder {
    pub(crate) fn push_monitor(&mut self, rule: MonitorRule, origin: Origin) -> Result<(), String> {
        if rule.selector.connector().is_some_and(str::is_empty) {
            return Err("monitor name must not be empty".to_owned());
        }
        if let Some(MonitorPosition::Relative { anchor, .. }) = rule.position()
            && anchor == rule.selector()
        {
            return Err(format!(
                "monitor position for `{}` cannot reference itself",
                describe(rule.selector())
            ));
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
            && rule.allow_tearing.is_none()
            && rule.max_render_time.is_none()
            && rule.rgb_range.is_none()
            && rule.hdr.is_none()
            && rule.sdr_brightness.is_none()
            && rule.background.is_none()
            && !rule.focus_at_startup
            && rule.style.is_empty()
            && rule.scrolling == crate::ScrollingOverride::default()
            && rule.struts.is_none()
        {
            return Err("monitor rule requires at least one field".to_owned());
        }
        if rule.refresh.is_some() && rule.mode.and_then(MonitorModeRequest::exact).is_none() {
            return Err("monitor refresh_hz requires an explicit mode size".to_owned());
        }
        if let (Some(budget), Some(refresh)) = (rule.max_render_time, rule.refresh)
            && u64::from(budget.milliseconds()) * 1_000_000
                > 1_000_000_000_000 / refresh.millihertz() as u64
        {
            return Err(
                "monitor max_render_time exceeds the requested refresh interval".to_owned(),
            );
        }
        if let Some(existing) = self
            .monitors
            .iter_mut()
            .find(|(existing, _)| existing.selector() == &rule.selector)
        {
            *existing = (rule, origin);
            return Ok(());
        }
        if self.monitors.len() == MONITOR_RULE_LIMIT {
            return Err(format!("monitor rule count exceeds {MONITOR_RULE_LIMIT}"));
        }
        self.monitors.push((rule, origin));
        Ok(())
    }

    pub(crate) fn push_workspace(&mut self, rule: WorkspaceRule) -> Result<(), String> {
        let number = rule.number();
        if rule.name.is_none()
            && rule.monitors.is_empty()
            && rule.layout == WorkspaceLayoutOverride::default()
            && rule.open_as_floating.is_none()
            && rule.style.is_empty()
        {
            return Err("workspace rule requires at least one field".to_owned());
        }
        if !self.layer_workspaces.insert(number) {
            return Err(format!("duplicate workspace rule `{number}`"));
        }
        if let Some(existing) = self
            .workspaces
            .iter_mut()
            .find(|existing| existing.number() == number)
        {
            *existing = rule;
            return Ok(());
        }
        if self.workspaces.len() == WORKSPACE_RULE_LIMIT {
            return Err(format!(
                "workspace rule count exceeds {WORKSPACE_RULE_LIMIT}"
            ));
        }
        self.workspaces.push(rule);
        Ok(())
    }

    pub(crate) fn begin_layer(&mut self) {
        self.layer_monitors.clear();
        self.layer_workspaces.clear();
    }

    pub(crate) fn validate_positions(&self) -> Result<(), (Origin, String)> {
        let edges: std::collections::HashMap<_, _> = self
            .monitors
            .iter()
            .filter_map(|(rule, origin)| {
                let MonitorPosition::Relative { anchor, .. } = rule.position()? else {
                    return None;
                };
                Some((rule.connector()?, (anchor.connector()?, origin)))
            })
            .collect();
        for (rule, _) in &self.monitors {
            let Some(mut name) = rule.connector() else {
                continue;
            };
            let mut path = Vec::new();
            while let Some(&(next, _)) = edges.get(name) {
                if let Some(first) = path.iter().position(|&seen| seen == name) {
                    let cycle = &path[first..];
                    let origin = Origin::latest(cycle.iter().map(|name| edges[name].1));
                    let names = cycle.join(" -> ");
                    return Err((origin, format!("monitor position cycle: {names} -> {name}")));
                }
                path.push(name);
                name = next;
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> (Arc<[MonitorRule]>, Arc<[WorkspaceRule]>) {
        (
            self.monitors.into_iter().map(|(rule, _)| rule).collect(),
            self.workspaces.into(),
        )
    }
}
