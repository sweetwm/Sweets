use std::time::{Duration, Instant};

/// calloop timer request drained once per event-loop turn
pub(crate) enum CursorInactivityTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, delay: Duration },
}

pub(crate) enum CursorInactivityDeadline {
    Stale,
    Pending(Duration),
    Expired,
}

pub(in crate::input) struct CursorInactivity {
    timeout: Option<Duration>,
    last_activity: Instant,
    armed: bool,
    revision: u64,
    update: CursorInactivityTimerUpdate,
}

impl CursorInactivity {
    pub(in crate::input) fn new(timeout: Option<Duration>) -> Self {
        Self {
            timeout,
            last_activity: Instant::now(),
            armed: false,
            revision: 0,
            update: CursorInactivityTimerUpdate::Unchanged,
        }
    }

    pub(in crate::input) fn is_enabled(&self) -> bool {
        self.timeout.is_some()
    }

    /// record genuine physical pointer input without touching the registration
    pub(in crate::input) fn record_activity(&mut self, now: Instant) {
        if self.timeout.is_some() {
            self.last_activity = now;
        }
    }

    /// replace the configured timeout, disarming when its value changed
    pub(in crate::input) fn replace_timeout(&mut self, timeout: Option<Duration>) {
        if self.timeout == timeout {
            return;
        }
        self.timeout = timeout;
        self.disarm();
    }

    /// arm while the cursor is visible and the policy is on, cancel otherwise
    pub(in crate::input) fn refresh(&mut self, cursor_visible: bool) {
        match (self.timeout.filter(|_| cursor_visible), self.armed) {
            (Some(timeout), false) => {
                self.armed = true;
                self.revision = self.revision.wrapping_add(1).max(1);
                self.last_activity = Instant::now();
                self.update = CursorInactivityTimerUpdate::Schedule {
                    revision: self.revision,
                    delay: timeout,
                };
            }
            (None, true) => self.disarm(),
            _ => {}
        }
    }

    /// restart the deadline after an explicit show without recording seat activity
    pub(in crate::input) fn restart(&mut self) {
        self.disarm();
        self.refresh(true);
    }

    pub(in crate::input) fn handle_timeout(
        &mut self,
        revision: u64,
        now: Instant,
    ) -> CursorInactivityDeadline {
        let Some(timeout) = self.timeout else {
            return CursorInactivityDeadline::Stale;
        };
        if !self.armed || revision != self.revision {
            return CursorInactivityDeadline::Stale;
        }
        let rested = now.saturating_duration_since(self.last_activity);
        match timeout.checked_sub(rested) {
            Some(remaining) if !remaining.is_zero() => CursorInactivityDeadline::Pending(remaining),
            _ => {
                self.armed = false;
                CursorInactivityDeadline::Expired
            }
        }
    }

    pub(in crate::input) fn take_update(&mut self) -> CursorInactivityTimerUpdate {
        std::mem::replace(&mut self.update, CursorInactivityTimerUpdate::Unchanged)
    }

    fn disarm(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        self.revision = self.revision.wrapping_add(1).max(1);
        self.update = CursorInactivityTimerUpdate::Cancel;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{CursorInactivity, CursorInactivityDeadline, CursorInactivityTimerUpdate};

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn scheduled(update: CursorInactivityTimerUpdate) -> (u64, Duration) {
        match update {
            CursorInactivityTimerUpdate::Schedule { revision, delay } => (revision, delay),
            _ => panic!("expected a scheduled registration"),
        }
    }

    fn armed() -> (CursorInactivity, u64) {
        let mut inactivity = CursorInactivity::new(Some(TIMEOUT));
        inactivity.refresh(true);
        let (revision, delay) = scheduled(inactivity.take_update());
        assert_eq!(delay, TIMEOUT);
        (inactivity, revision)
    }

    #[test]
    fn a_disabled_timeout_never_arms() {
        let mut inactivity = CursorInactivity::new(None);
        inactivity.refresh(true);
        assert!(matches!(
            inactivity.take_update(),
            CursorInactivityTimerUpdate::Unchanged
        ));
    }

    #[test]
    fn a_hidden_cursor_cancels_and_a_revealed_one_re_arms() {
        let (mut inactivity, _) = armed();
        inactivity.refresh(false);
        assert!(matches!(
            inactivity.take_update(),
            CursorInactivityTimerUpdate::Cancel
        ));
        inactivity.refresh(true);
        assert!(matches!(
            inactivity.take_update(),
            CursorInactivityTimerUpdate::Schedule { .. }
        ));
    }

    #[test]
    fn repeated_refreshes_do_not_re_register_the_source() {
        let (mut inactivity, _) = armed();
        inactivity.refresh(true);
        inactivity.record_activity(Instant::now());
        inactivity.refresh(true);
        assert!(matches!(
            inactivity.take_update(),
            CursorInactivityTimerUpdate::Unchanged
        ));
    }

    #[test]
    fn activity_reschedules_the_registration_instead_of_expiring_it() {
        let (mut inactivity, revision) = armed();
        let start = Instant::now();
        inactivity.record_activity(start + Duration::from_secs(4));
        let deadline = inactivity.handle_timeout(revision, start + TIMEOUT);
        let CursorInactivityDeadline::Pending(remaining) = deadline else {
            panic!("expected a rescheduled deadline");
        };
        assert_eq!(remaining, Duration::from_secs(4));
    }

    #[test]
    fn a_rested_pointer_expires_once_and_disarms() {
        let (mut inactivity, revision) = armed();
        let expiry = Instant::now() + TIMEOUT + Duration::from_millis(1);
        assert!(matches!(
            inactivity.handle_timeout(revision, expiry),
            CursorInactivityDeadline::Expired
        ));
        assert!(matches!(
            inactivity.handle_timeout(revision, expiry),
            CursorInactivityDeadline::Stale
        ));
    }

    #[test]
    fn a_superseded_registration_is_stale() {
        let (mut inactivity, revision) = armed();
        inactivity.refresh(false);
        inactivity.refresh(true);
        assert!(matches!(
            inactivity.handle_timeout(revision, Instant::now() + TIMEOUT),
            CursorInactivityDeadline::Stale
        ));
    }

    #[test]
    fn explicit_show_retires_an_armed_deadline_and_grants_the_full_timeout() {
        let (mut inactivity, old_revision) = armed();
        inactivity.record_activity(Instant::now() - TIMEOUT);
        let before_show = Instant::now();
        inactivity.restart();
        let (revision, delay) = scheduled(inactivity.take_update());
        assert_eq!(delay, TIMEOUT);
        assert!(matches!(
            inactivity.handle_timeout(old_revision, before_show + TIMEOUT),
            CursorInactivityDeadline::Stale
        ));
        assert!(matches!(
            inactivity.handle_timeout(revision, before_show + Duration::from_secs(1)),
            CursorInactivityDeadline::Pending(remaining) if remaining >= Duration::from_secs(4)
        ));
    }

    #[test]
    fn changing_the_timeout_value_re_registers_at_the_new_delay() {
        let (mut inactivity, revision) = armed();
        inactivity.replace_timeout(Some(Duration::from_secs(30)));
        inactivity.refresh(true);
        let (new_revision, delay) = scheduled(inactivity.take_update());
        assert_eq!(delay, Duration::from_secs(30));
        assert_ne!(new_revision, revision);
    }
}
