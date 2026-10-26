use std::time::{Duration, Instant};

use sweets_ipc::{EventFilter, EventKind, EventReplayQuery, InputActivitySnapshot, InputId};

use super::IpcServer;

const PUBLISH_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct InputActivity {
    since: Option<u64>,
    target: Option<InputId>,
    published: Option<InputId>,
    last_published: Option<Instant>,
    invalidated: bool,
}

impl InputActivity {
    pub(crate) fn enabled(&self) -> bool {
        self.since.is_some()
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool, sequence: u64) {
        if enabled == self.enabled() {
            return;
        }
        *self = Self {
            since: enabled.then_some(sequence),
            ..Self::default()
        };
    }

    pub(crate) fn observe(&mut self, id: &str) {
        if self.enabled() && self.target.as_ref().map(|id| id.0.as_str()) != Some(id) {
            self.target = Some(InputId(id.to_owned()));
        }
    }

    pub(crate) fn remove(&mut self, id: &str) {
        if self.target.as_ref().is_some_and(|target| target.0 == id) {
            self.target = None;
        }
        if self
            .published
            .as_ref()
            .is_some_and(|published| published.0 == id)
        {
            self.published = None;
            self.invalidated = true;
        }
    }

    pub(crate) fn retain(&mut self, mut live: impl FnMut(&str) -> bool) {
        if self.target.as_ref().is_some_and(|id| !live(&id.0)) {
            self.target = None;
        }
        if self.published.as_ref().is_some_and(|id| !live(&id.0)) {
            self.published = None;
            self.invalidated = true;
        }
    }

    pub(crate) fn snapshot(&self) -> InputActivitySnapshot {
        InputActivitySnapshot {
            input: self.published.clone(),
        }
    }

    pub(crate) fn deadline(&self, now: Instant) -> Option<Instant> {
        (self.enabled() && (self.invalidated || self.target != self.published)).then(|| {
            self.last_published
                .map_or(now, |last| last + PUBLISH_INTERVAL)
        })
    }

    fn publish(&mut self, now: Instant) -> Option<InputActivitySnapshot> {
        if self.deadline(now)? > now {
            return None;
        }
        self.published.clone_from(&self.target);
        self.last_published = Some(now);
        self.invalidated = false;
        Some(self.snapshot())
    }

    fn covers(&self, query: &EventReplayQuery) -> bool {
        !query.filters.contains(&EventFilter::InputActivity)
            || self.since.is_some_and(|since| query.after >= since)
    }
}

impl IpcServer {
    pub(crate) fn has_activity_subscribers(&self) -> bool {
        !self.activity_subscribers.is_empty()
    }

    pub(crate) fn refresh_activity_interest(&mut self) {
        if !self.has_activity_subscribers() {
            self.pause_input_activity();
        }
    }

    pub(crate) fn resume_input_activity(&mut self) {
        if !self.activity.enabled() {
            let boundary = self.events.reserve_gap();
            self.replay.skip_through(boundary);
            self.activity.set_enabled(true, boundary);
        }
    }

    pub(crate) fn pause_input_activity(&mut self) {
        if self.activity.enabled() {
            self.activity.set_enabled(false, self.events.sequence());
            // invalidate history across unobserved time and retire pre-lock device identities
            let boundary = self.events.reserve_gap();
            self.replay.skip_through(boundary);
        }
    }

    pub(crate) fn publish_input_activity(
        &mut self,
        now: Instant,
        handle: &calloop::LoopHandle<'static, crate::compositor::State>,
    ) {
        if let Some(snapshot) = self.activity.publish(now) {
            let event = self.events.next(EventKind::InputActivity(snapshot));
            let had_subscribers = self.has_subscribers();
            self.broadcast(&event, handle);
            self.finish_event_delivery(had_subscribers);
            self.refresh_interests(handle);
        }
    }

    pub(super) fn validate_activity_replay(
        &self,
        query: &EventReplayQuery,
    ) -> Result<(), sweets_ipc::IpcError> {
        if query.after > self.sequence() {
            return Err(sweets_ipc::IpcError::new(
                sweets_ipc::ErrorCode::InvalidRequest,
                "event sequence is ahead of the current sequence",
            ));
        }
        if !self.activity.covers(query) {
            return Err(sweets_ipc::IpcError::new(
                sweets_ipc::ErrorCode::TooOld,
                "input activity was not observed throughout this interval",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
