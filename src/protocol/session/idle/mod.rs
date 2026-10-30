mod dispatch;

use std::time::{Duration, Instant};

use smithay::{
    reexports::{
        wayland_protocols::ext::idle_notify::v1::server::{
            ext_idle_notification_v1::ExtIdleNotificationV1,
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
        wayland_server::{
            DisplayHandle, Resource, backend::GlobalId, protocol::wl_surface::WlSurface,
        },
    },
    wayland::idle_inhibit::IdleInhibitManagerState,
};
use tracing::{debug, warn};

use super::State;
use crate::input::InputOrigin;

const IDLE_NOTIFY_VERSION: u32 = 2;
const MAX_IDLE_NOTIFICATIONS: usize = 128;

pub(crate) enum IdleTimerUpdate {
    Unchanged,
    Cancel,
    Schedule { revision: u64, delay: Duration },
}

pub(in crate::protocol) struct IdleState {
    _notifier_global: GlobalId,
    _inhibit_manager: IdleInhibitManagerState,
    notifications: Vec<IdleNotification>,
    inhibitors: Vec<WlSurface>,
    sources: IdleInhibitSources,
    inhibited: bool,
    timer_revision: u64,
    timer_dirty: bool,
}

/// the live sources currently holding the session's idle timers off
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct IdleInhibitSources {
    /// a live, visible `idle-inhibit-unstable-v1` inhibitor surface
    clients: bool,
    /// a mapped view whose `idle_inhibit` window rule is satisfied
    rules: bool,
    users: bool,
}

impl IdleInhibitSources {
    fn inhibited(self) -> bool {
        self.clients || self.rules || self.users
    }
}

struct IdleNotification {
    resource: ExtIdleNotificationV1,
    timeout: Duration,
    deadline: Option<Instant>,
    idle: bool,
    ignores_inhibitors: bool,
}

impl IdleState {
    pub(in crate::protocol) fn new(display: &DisplayHandle) -> Self {
        let notifier_global =
            display.create_global::<State, ExtIdleNotifierV1, _>(IDLE_NOTIFY_VERSION, ());
        Self {
            _notifier_global: notifier_global,
            _inhibit_manager: IdleInhibitManagerState::new::<State>(display),
            notifications: Vec::new(),
            inhibitors: Vec::new(),
            sources: IdleInhibitSources::default(),
            inhibited: false,
            timer_revision: 0,
            timer_dirty: false,
        }
    }

    fn add_notification(
        &mut self,
        resource: ExtIdleNotificationV1,
        timeout: Duration,
        ignores_inhibitors: bool,
        now: Instant,
    ) {
        if self.notifications.len() == MAX_IDLE_NOTIFICATIONS {
            warn!("ignored idle notification above the session resource limit");
            return;
        }
        let deadline = (ignores_inhibitors || !self.inhibited).then(|| deadline_from(now, timeout));
        self.notifications.push(IdleNotification {
            resource,
            timeout,
            deadline,
            idle: false,
            ignores_inhibitors,
        });
        self.mark_timer_dirty();
    }

    fn remove_notification(&mut self, resource: &ExtIdleNotificationV1) {
        let previous = self.notifications.len();
        self.notifications
            .retain(|notification| notification.resource != *resource);
        if self.notifications.len() != previous {
            self.mark_timer_dirty();
        }
    }

    fn notify_activity(&mut self, now: Instant) {
        let mut changed = false;
        for notification in &mut self.notifications {
            if notification.idle {
                notification.resource.resumed();
                notification.idle = false;
            }
            let deadline = (notification.ignores_inhibitors || !self.inhibited)
                .then(|| deadline_from(now, notification.timeout));
            changed |= notification.deadline != deadline;
            notification.deadline = deadline;
        }
        if changed {
            self.mark_timer_dirty();
        }
    }

    fn set_sources(&mut self, sources: IdleInhibitSources, now: Instant) {
        if self.sources != sources {
            debug!(
                clients = sources.clients,
                rules = sources.rules,
                users = sources.users,
                "idle inhibition sources changed"
            );
            self.sources = sources;
        }
        self.set_inhibited(sources.inhibited(), now);
    }

    fn set_inhibited(&mut self, inhibited: bool, now: Instant) {
        if self.inhibited == inhibited {
            return;
        }
        self.inhibited = inhibited;
        for notification in &mut self.notifications {
            if notification.ignores_inhibitors {
                continue;
            }
            if inhibited {
                if notification.idle {
                    notification.resource.resumed();
                    notification.idle = false;
                }
                notification.deadline = None;
            } else {
                notification.deadline = Some(deadline_from(now, notification.timeout));
            }
        }
        self.mark_timer_dirty();
    }

    fn handle_timeout(&mut self, revision: u64, now: Instant) {
        if revision != self.timer_revision {
            return;
        }
        for notification in &mut self.notifications {
            if notification
                .deadline
                .is_some_and(|deadline| deadline <= now)
            {
                notification.deadline = None;
                if !notification.idle && (notification.ignores_inhibitors || !self.inhibited) {
                    notification.resource.idled();
                    notification.idle = true;
                }
            }
        }
        self.mark_timer_dirty();
    }

    fn take_timer_update(&mut self, now: Instant) -> IdleTimerUpdate {
        if !self.timer_dirty {
            return IdleTimerUpdate::Unchanged;
        }
        self.timer_dirty = false;
        self.notifications
            .retain(|notification| notification.resource.is_alive());
        let Some(deadline) = self
            .notifications
            .iter()
            .filter_map(|notification| notification.deadline)
            .min()
        else {
            return IdleTimerUpdate::Cancel;
        };
        IdleTimerUpdate::Schedule {
            revision: self.timer_revision,
            delay: deadline.saturating_duration_since(now),
        }
    }

    fn mark_timer_dirty(&mut self) {
        self.timer_revision = self.timer_revision.wrapping_add(1);
        self.timer_dirty = true;
    }
}

impl State {
    pub(crate) fn set_window_keep_awake(
        &mut self,
        id: crate::desktop::ViewId,
        enabled: bool,
    ) -> bool {
        let changed = self.shell.set_window_keep_awake(id, enabled);
        self.refresh_idle_inhibition();
        changed
    }

    pub(crate) fn notify_user_activity(&mut self, _origin: InputOrigin) {
        self.idle.notify_activity(Instant::now());
    }

    /// recomputes every inhibitor source from live state
    pub(crate) fn refresh_idle_inhibition(&mut self) {
        self.idle.inhibitors.retain(Resource::is_alive);
        let inhibitors = self.idle.inhibitors.clone();
        let clients = inhibitors.iter().any(|surface| {
            inhibitor_is_effective(surface.is_alive(), self.surface_is_visible(surface))
        });
        // Window contributions are suppressed while the secure lock hides the desktop.
        let rules = !self.is_session_locked() && self.shell.rule_idle_inhibition();
        let users = !self.is_session_locked() && self.shell.user_idle_inhibition();
        self.idle.set_sources(
            IdleInhibitSources {
                clients,
                rules,
                users,
            },
            Instant::now(),
        );
    }

    pub(crate) fn take_idle_timer_update(&mut self) -> IdleTimerUpdate {
        self.idle.take_timer_update(Instant::now())
    }

    pub(crate) fn handle_idle_timeout(&mut self, revision: u64) {
        self.idle.handle_timeout(revision, Instant::now());
    }
}

fn deadline_from(now: Instant, timeout: Duration) -> Instant {
    now.checked_add(timeout).unwrap_or(now)
}

fn inhibitor_is_effective(alive: bool, visible: bool) -> bool {
    alive && visible
}

#[cfg(test)]
mod tests {
    use super::{IdleInhibitSources, inhibitor_is_effective};

    #[test]
    fn only_live_visible_surfaces_inhibit_idle() {
        assert!(inhibitor_is_effective(true, true));
        assert!(!inhibitor_is_effective(true, false));
        assert!(!inhibitor_is_effective(false, true));
    }

    #[test]
    fn either_source_alone_holds_idle_inhibition() {
        assert!(!IdleInhibitSources::default().inhibited());
        assert!(
            IdleInhibitSources {
                clients: true,
                rules: false,
                users: false,
            }
            .inhibited()
        );
        assert!(
            IdleInhibitSources {
                clients: false,
                rules: true,
                users: false,
            }
            .inhibited()
        );
    }
}
