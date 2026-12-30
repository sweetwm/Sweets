use std::{io, num::NonZeroU64, sync::Arc};

use calloop::{Dispatcher, Interest, LoopHandle, RegistrationToken, generic::Generic};
use sweets_ipc::{
    Event, EventFilter, EventReplay, EventReplayQuery, EventResumeAck, IpcError, encode_event,
};
use tracing::{debug, warn};

use crate::compositor::State;

use super::{IpcConnection, ObservationFailureTransition, ObservedState, server::IpcServer};

type ClientDispatcher = Dispatcher<'static, Generic<IpcConnection, io::Error>, State>;

pub(super) struct Client {
    token: RegistrationToken,
    dispatcher: ClientDispatcher,
    write_interest: bool,
}

impl Client {
    pub(super) fn new(token: RegistrationToken, dispatcher: ClientDispatcher) -> Self {
        Self {
            token,
            dispatcher,
            write_interest: false,
        }
    }

    fn matches(&self, filter: EventFilter) -> bool {
        self.dispatcher.as_source_ref().get_ref().matches(filter)
    }

    fn deliver(&self, frame: Arc<[u8]>) -> io::Result<()> {
        let source = self.dispatcher.as_source_ref();
        let connection = source.get_ref();
        connection.enqueue_event(frame)?;
        connection.flush_output()
    }

    fn has_pending_output(&self) -> bool {
        self.dispatcher
            .as_source_ref()
            .get_ref()
            .has_pending_output()
    }

    fn has_pending_response(&self) -> bool {
        self.dispatcher
            .as_source_ref()
            .get_ref()
            .has_pending_response()
    }

    pub(super) fn respond(&self, response: &sweets_ipc::Response) -> io::Result<()> {
        self.dispatcher
            .as_source_ref()
            .get_ref()
            .send_response(response)
    }

    fn take_deadline(&self) -> Option<RegistrationToken> {
        self.dispatcher.as_source_ref().get_ref().take_deadline()
    }

    fn set_write_interest(&mut self, enabled: bool, handle: &LoopHandle<'static, State>) {
        if self.write_interest == enabled {
            return;
        }
        let subscribed = self.dispatcher.as_source_ref().get_ref().is_subscribed();
        self.dispatcher.as_source_mut().interest = match (enabled, subscribed) {
            (true, true) => Interest::BOTH,
            // a one-shot peer may half-close after its request, which would stay readable
            (true, false) => Interest::WRITE,
            (false, _) => Interest::READ,
        };
        self.write_interest = enabled;
        if let Err(error) = handle.update(&self.token) {
            warn!(client_token = ?self.token, %error, "failed to update IPC client interest");
        }
    }
}

impl IpcServer {
    pub(crate) fn finish_interactive(
        &mut self,
        id: u64,
        response: &sweets_ipc::Response,
        handle: &LoopHandle<'static, State>,
    ) {
        if let Some(client) = self.clients.remove(&id) {
            // these fixed-shape replies are far below what an empty socket accepts
            if let Err(error) = client.respond(response) {
                debug!(client_id = id, %error, "closed unreadable interactive IPC client");
            }
            handle.remove(client.token);
        }
    }

    pub(crate) fn has_subscribers(&self) -> bool {
        !self.subscribers.is_empty()
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.events.sequence()
    }

    pub(crate) fn seed_events(&mut self, observed: ObservedState) {
        self.events.seed(observed);
        self.replay.begin(self.events.sequence());
    }

    pub(crate) fn settled_observation(&self) -> Option<&ObservedState> {
        self.events.settled_observation()
    }

    pub(crate) fn note_observation_failure(&mut self) -> ObservationFailureTransition {
        self.events.note_observation_failure()
    }

    pub(crate) fn finish_observation_recovery(&mut self) -> Option<NonZeroU64> {
        self.events.finish_observation_recovery()
    }

    pub(crate) fn publish(&mut self, observed: ObservedState, handle: &LoopHandle<'static, State>) {
        let had_subscribers = self.has_subscribers();
        for event in self.events.observe(observed) {
            self.broadcast(&event, handle);
        }
        self.finish_event_delivery(had_subscribers);
        self.refresh_interests(handle);
    }

    pub(crate) fn replay_events(&self, query: EventReplayQuery) -> Result<EventReplay, IpcError> {
        self.validate_activity_replay(&query)?;
        self.replay.replay(query, self.events.sequence())
    }

    pub(crate) fn resume_events(
        &self,
        query: EventReplayQuery,
    ) -> Result<EventResumeAck, IpcError> {
        if let Err(error) = self.validate_activity_replay(&query) {
            if error.code != sweets_ipc::ErrorCode::TooOld {
                return Err(error);
            }
            return Ok(EventResumeAck {
                after: query.after,
                sequence: self.sequence(),
                filters: query.filters,
                status: sweets_ipc::EventResumeStatus::TooOld,
                events: Vec::new(),
            });
        }
        self.replay.resume(query, self.events.sequence())
    }

    pub(crate) fn refresh_interests(&mut self, handle: &LoopHandle<'static, State>) {
        for id in &self.subscribers {
            if let Some(client) = self.clients.get_mut(id) {
                client.set_write_interest(client.has_pending_output(), handle);
                if !client.has_pending_response()
                    && let Some(deadline) = client.take_deadline()
                {
                    handle.remove(deadline);
                }
            }
        }
    }

    /// keeps a one-shot client until its reply is sent or its deadline expires
    pub(crate) fn queue_reply(&mut self, id: u64) {
        self.replying.insert(id);
    }

    /// must run outside client callbacks, which already borrow their dispatcher
    pub(crate) fn watch_queued_replies(&mut self, handle: &LoopHandle<'static, State>) {
        for id in self.replying.drain() {
            if let Some(client) = self.clients.get_mut(&id) {
                client.set_write_interest(true, handle);
            }
        }
    }

    pub(crate) fn shutdown(&mut self, handle: &LoopHandle<'static, State>) {
        if let Some(event) = self.events.shutdown_event() {
            self.broadcast(&event, handle);
        }
        if let Some(token) = self.listener_token.take() {
            handle.remove(token);
        }
        for (id, client) in self.clients.drain() {
            if let Some(deadline) = client.take_deadline() {
                handle.remove(deadline);
            }
            handle.remove(client.token);
            debug!(client_id = id, "closed IPC client during shutdown");
        }
        self.subscribers.clear();
        self.replying.clear();
        self.activity_subscribers.clear();
        if let Some(token) = self.activity_timer.take() {
            handle.remove(token);
        }
        self.socket.take();
    }

    pub(super) fn broadcast(&mut self, event: &Event, handle: &LoopHandle<'static, State>) {
        let frame: Arc<[u8]> = match encode_event(event) {
            Ok(frame) => Arc::from(frame),
            Err(error) => {
                warn!(%error, "failed to serialize bounded IPC event");
                self.replay.skip_through(event.sequence);
                return;
            }
        };
        self.replay.record(event, frame.len());
        let filter = event.event.filter();
        let mut evicted = Vec::new();
        for id in &self.subscribers {
            let Some(client) = self.clients.get(id) else {
                continue;
            };
            if !client.matches(filter) {
                continue;
            }
            if let Err(error) = client.deliver(Arc::clone(&frame)) {
                debug!(client_id = id, %error, "evicted unreadable or slow IPC subscriber");
                evicted.push(*id);
            }
        }
        for id in evicted {
            self.subscribers.remove(&id);
            self.activity_subscribers.remove(&id);
            if let Some(client) = self.clients.remove(&id) {
                if let Some(deadline) = client.take_deadline() {
                    handle.remove(deadline);
                }
                handle.remove(client.token);
            }
        }
    }

    pub(super) fn finish_event_delivery(&mut self, had_subscribers: bool) {
        self.refresh_activity_interest();
        if had_subscribers && !self.has_subscribers() {
            self.events.break_observation();
            self.replay.end();
        }
    }
}
