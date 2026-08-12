use std::collections::VecDeque;

use sweets_ipc::{
    ErrorCode, Event, EventReplay, EventReplayQuery, EventResumeAck, EventResumeStatus, IpcError,
    MAX_REPLAY_BYTES, MAX_REPLAY_EVENTS,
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

    pub(super) fn resume(
        &self,
        query: EventReplayQuery,
        sequence: u64,
    ) -> Result<EventResumeAck, IpcError> {
        if query.after > sequence {
            return Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "event resume sequence is ahead of the current sequence",
            ));
        }
        let after = query.after;
        let filters = query.filters.clone();
        let (status, events) = match self.replay(query, sequence) {
            Ok(replay) => (EventResumeStatus::Replayed, replay.events),
            Err(error) if error.code == ErrorCode::TooOld => {
                (EventResumeStatus::TooOld, Vec::new())
            }
            Err(error) => return Err(error),
        };
        Ok(EventResumeAck {
            after,
            sequence,
            filters,
            status,
            events,
        })
    }
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{
        ErrorCode, Event, EventFilter, EventKind, EventReplayQuery, EventResumeStatus, FocusEvent,
        OutputEvent, OutputId, PROTOCOL_VERSION, Response, ResponseData, WindowId, encode_event,
        encode_response,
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
        let resumed = replay
            .resume(query(1), sweets_ipc::MAX_REPLAY_EVENTS as u64 + 1)
            .expect("maximum-count resume must succeed");
        let encoded = encode_response(&Response::success(2, ResponseData::Resumed(resumed)))
            .expect("maximum-count resume must fit the response frame");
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
    fn resume_is_live_on_typed_expiry_but_rejects_a_future_cursor() {
        let mut replay = ReplayLog::default();
        replay.begin(0);
        let event = focus_event(1);
        let encoded = encode_event(&event).expect("bounded event must encode");
        replay.record(&event, encoded.len());

        let resumed = replay
            .resume(query(0), 1)
            .expect("retained resume must succeed");
        assert_eq!(resumed.status, EventResumeStatus::Replayed);
        assert_eq!(resumed.events, [event]);

        replay.end();
        let expired = replay
            .resume(query(1), 1)
            .expect("expired resume must establish typed recovery");
        assert_eq!(expired.sequence, 1);
        assert_eq!(expired.status, EventResumeStatus::TooOld);
        assert!(expired.events.is_empty());

        let error = replay
            .resume(query(2), 1)
            .expect_err("future resume cursor must fail without subscribing");
        assert_eq!(error.code, ErrorCode::InvalidRequest);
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
        let resumed = replay
            .resume(
                EventReplayQuery {
                    after: replay.available_after,
                    filters: vec![EventFilter::Output],
                },
                8,
            )
            .expect("maximum-byte resume must succeed");
        let encoded = encode_response(&Response::success(2, ResponseData::Resumed(resumed)))
            .expect("maximum-byte resume must fit the response frame");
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
                focused: Some(WindowId(sequence)),
            }),
        }
    }
}
