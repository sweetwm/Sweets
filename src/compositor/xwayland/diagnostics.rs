use super::{
    XWaylandRuntime,
    supervisor::{MAX_CONSECUTIVE_FAILURES, STABLE_GENERATION_AGE},
};

impl XWaylandRuntime {
    pub(crate) fn snapshot(
        &self,
        configured_enabled: bool,
        windows: (usize, usize, usize),
    ) -> sweets_ipc::XWaylandSnapshot {
        let (managed_windows, pending_windows, unmanaged_windows) = windows;
        sweets_ipc::XWaylandSnapshot {
            lifecycle: self.lifecycle,
            configured_enabled,
            effective_enabled: self.enabled_at_start,
            display: self.display_number.map(|number| format!(":{number}")),
            generation: self.generation,
            consecutive_failures: self.restart_policy.consecutive_failures(),
            failure_limit: MAX_CONSECUTIVE_FAILURES,
            retry_delay_ms: self.retry_delay.map(duration_milliseconds),
            stable_reset_ms: duration_milliseconds(STABLE_GENERATION_AGE),
            stale_display: self.stale_display,
            restart_required: configured_enabled != self.enabled_at_start,
            managed_windows: bounded_count(managed_windows),
            pending_windows: bounded_count(pending_windows),
            unmanaged_windows: bounded_count(unmanaged_windows),
        }
    }
}

fn duration_milliseconds(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn bounded_count(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}
