use std::sync::Arc;

const MONITOR_RULE_LIMIT: usize = 32;
const WORKSPACE_RULE_LIMIT: usize = 10;

/// Configured logical position for one connector name
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRule {
    name: String,
    position: (i32, i32),
}

impl MonitorRule {
    fn new(name: String, position: (i32, i32)) -> Self {
        Self { name, position }
    }

    /// User-visible connector name matched by this rule
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Requested logical `(x, y)` position
    pub fn position(&self) -> (i32, i32) {
        self.position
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
        position: (i32, i32),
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
        self.monitors.push(MonitorRule::new(name, position));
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
