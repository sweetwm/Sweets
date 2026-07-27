use std::sync::Arc;

const MONITOR_RULE_LIMIT: usize = 32;
const WORKSPACE_RULE_LIMIT: usize = 10;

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

/// Configured desired state for one connector name
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRule {
    name: String,
    position: Option<(i32, i32)>,
    mode: Option<MonitorMode>,
    refresh: Option<RefreshRate>,
    enabled: Option<bool>,
}

impl MonitorRule {
    fn new(
        name: String,
        position: Option<(i32, i32)>,
        mode: Option<MonitorMode>,
        refresh: Option<RefreshRate>,
        enabled: Option<bool>,
    ) -> Self {
        Self {
            name,
            position,
            mode,
            refresh,
            enabled,
        }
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

    /// Requested connector enablement, or enabled backend policy when omitted
    pub fn enabled(&self) -> Option<bool> {
        self.enabled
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
}

impl OutputBuilder {
    pub(crate) fn push_monitor(
        &mut self,
        name: String,
        position: Option<(i32, i32)>,
        mode: Option<(u16, u16)>,
        refresh_millihertz: Option<i32>,
        enabled: Option<bool>,
    ) -> Result<(), String> {
        if name.is_empty() {
            return Err("monitor name must not be empty".to_owned());
        }
        if self.monitors.len() == MONITOR_RULE_LIMIT {
            return Err(format!("monitor rule count exceeds {MONITOR_RULE_LIMIT}"));
        }
        if self.monitors.iter().any(|rule| rule.name() == name) {
            return Err(format!("duplicate monitor rule `{name}`"));
        }
        if position.is_none() && mode.is_none() && refresh_millihertz.is_none() && enabled.is_none()
        {
            return Err("monitor rule requires at least one field".to_owned());
        }
        if refresh_millihertz.is_some() && mode.is_none() {
            return Err("monitor refresh_hz requires a mode field".to_owned());
        }
        self.monitors.push(MonitorRule::new(
            name,
            position,
            mode.map(|(width, height)| MonitorMode { width, height }),
            refresh_millihertz.map(RefreshRate),
            enabled,
        ));
        Ok(())
    }

    pub(crate) fn push_workspace(&mut self, number: u8, monitor: String) -> Result<(), String> {
        if monitor.is_empty() {
            return Err("workspace monitor name must not be empty".to_owned());
        }
        if self.workspaces.len() == WORKSPACE_RULE_LIMIT {
            return Err(format!(
                "workspace rule count exceeds {WORKSPACE_RULE_LIMIT}"
            ));
        }
        if self.workspaces.iter().any(|rule| rule.number() == number) {
            return Err(format!("duplicate workspace rule `{number}`"));
        }
        self.workspaces.push(WorkspaceRule::new(number, monitor));
        Ok(())
    }

    pub(crate) fn finish(self) -> (Arc<[MonitorRule]>, Arc<[WorkspaceRule]>) {
        (self.monitors.into(), self.workspaces.into())
    }
}
