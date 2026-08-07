use std::collections::VecDeque;

use sweets_ipc::{
    ErrorCode, Event, EventReplay, EventReplayQuery, IpcError, MAX_REPLAY_BYTES, MAX_REPLAY_EVENTS,
};

struct StoredEvent {
    event: Event,
    encoded_bytes: usize,
}

#[derive(Default)]
pub(super) struct ReplayLog {
    events: VecDeque<StoredEvent>,
    encoded_bytes: usize,
    available_after: u64,
    active: bool,
}

impl ReplayLog {
    pub(super) fn begin(&mut self, sequence: u64) {
        self.events.clear();
        self.encoded_bytes = 0;
        self.available_after = sequence;
        self.active = true;
    }

    pub(super) fn end(&mut self) {
        self.events.clear();
        self.encoded_bytes = 0;
        self.active = false;
    }

    pub(super) fn record(&mut self, event: &Event, encoded_bytes: usize) {
        if !self.active {
            return;
        }
        if encoded_bytes > MAX_REPLAY_BYTES {
            self.skip_through(event.sequence);
            return;
        }
        self.events.push_back(StoredEvent {
            event: event.clone(),
            encoded_bytes,
        });
        self.encoded_bytes += encoded_bytes;
        while self.events.len() > MAX_REPLAY_EVENTS || self.encoded_bytes > MAX_REPLAY_BYTES {
            let Some(expired) = self.events.pop_front() else {
                break;
            };
            self.encoded_bytes -= expired.encoded_bytes;
            self.available_after = expired.event.sequence;
        }
    }

    pub(super) fn skip_through(&mut self, sequence: u64) {
        self.events.clear();
        self.encoded_bytes = 0;
        self.available_after = sequence;
    }

    pub(super) fn replay(
        &self,
        query: EventReplayQuery,
        sequence: u64,
    ) -> Result<EventReplay, IpcError> {
        if query.after > sequence {
            return Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "event replay sequence is ahead of the current sequence",
            ));
        }
        if !self.active || query.after < self.available_after {
            return Err(IpcError::new(
                ErrorCode::TooOld,
                format!(
                    "event replay is unavailable after sequence {}; refresh from current sequence {sequence}",
                    query.after
                ),
            ));
        }
        let events = self
            .events
            .iter()
            .filter(|stored| {
                stored.event.sequence > query.after
                    && query.filters.contains(&stored.event.event.filter())
            })
            .map(|stored| stored.event.clone())
            .collect();
        Ok(EventReplay {
            after: query.after,
            sequence,
            filters: query.filters,
            events,
        })
    }
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{
        ErrorCode, Event, EventFilter, EventKind, EventReplayQuery, FocusEvent, OutputEvent,
        OutputId, PROTOCOL_VERSION, Response, ResponseData, ViewId, encode_event, encode_response,
    };

    use super::ReplayLog;

    #[test]
    fn replay_history_is_bounded_and_fails_closed_across_gaps() {
        let mut replay = ReplayLog::default();
        replay.begin(0);
        let error = replay
            .replay(query(1), 0)
            .expect_err("a future sequence must fail");
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        for sequence in 1..=(sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1) {
            let event = focus_event(sequence);
            let encoded = encode_event(&event).expect("bounded event must encode");
            replay.record(&event, encoded.len());
        }

        let error = replay
            .replay(query(0), sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1)
            .expect_err("an expired sequence must fail");
        assert_eq!(error.code, ErrorCode::TooOld);
        let response = replay
            .replay(query(1), sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1)
            .expect("the exact retained boundary must replay");
        assert_eq!(response.events.len(), sweets_ipc::MAX_REPLAY_EVENTS);
        let encoded = encode_response(&Response::success(
            1,
            ResponseData::ReplayedEvents(response),
        ))
        .expect("maximum-count replay must fit the response frame");
        assert!(encoded.len() <= sweets_ipc::MAX_RESPONSE_BYTES);

        replay.end();
        let error = replay
            .replay(
                query(sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1),
                sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1,
            )
            .expect_err("inactive observation must never claim continuous history");
        assert_eq!(error.code, ErrorCode::TooOld);
    }

    #[test]
    fn replay_byte_budget_keeps_worst_case_response_bounded() {
        let mut replay = ReplayLog::default();
        replay.begin(0);
        for sequence in 1..=8 {
            let event = Event {
                version: PROTOCOL_VERSION,
                sequence,
                event: EventKind::Output(OutputEvent {
                    outputs: vec![OutputId("\u{1}".repeat(512)); 16],
                }),
            };
            let encoded = encode_event(&event).expect("large bounded event must encode");
            replay.record(&event, encoded.len());
        }
        assert!(replay.encoded_bytes <= sweets_ipc::MAX_REPLAY_BYTES);
        assert!(replay.events.len() < 8);

        let response = replay
            .replay(
                EventReplayQuery {
                    after: replay.available_after,
                    filters: vec![EventFilter::Output],
                },
                8,
            )
            .expect("retained byte boundary must replay");
        let encoded = encode_response(&Response::success(
            1,
            ResponseData::ReplayedEvents(response),
        ))
        .expect("maximum-byte replay must fit the response frame");
        assert!(encoded.len() <= sweets_ipc::MAX_RESPONSE_BYTES);
    }

    fn query(after: u64) -> EventReplayQuery {
        EventReplayQuery {
            after,
            filters: vec![EventFilter::Focus],
        }
    }

    fn focus_event(sequence: u64) -> Event {
        Event {
            version: PROTOCOL_VERSION,
            sequence,
            event: EventKind::Focus(FocusEvent {
                focused: Some(ViewId(sequence)),
            }),
        }
    }
}
