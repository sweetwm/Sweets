use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

use sweets_ipc::{
    EventKind, EventResumeStatus, MAX_EVENT_BYTES, MAX_RESPONSE_BYTES, Outcome, Request,
    RequestKind, ResponseData, decode_event, decode_response, encode_request,
};

use super::{Error, connect, server_error, validate_response};

pub(super) fn run(
    path: &PathBuf,
    request: Request,
    json: bool,
    identify: bool,
) -> Result<(), Error> {
    let mut stream = connect(path)?;
    let expected_id = request.id;
    let encoded = encode_request(&request).map_err(Error::Frame)?;
    stream.write_all(&encoded).map_err(Error::Io)?;

    let mut reader = FrameReader::default();
    let response = reader
        .next(&mut stream, MAX_RESPONSE_BYTES)?
        .ok_or_else(|| Error::Protocol("subscription ended before acknowledgment".to_owned()))
        .and_then(|frame| decode_response(&frame).map_err(Error::Frame))?;
    validate_response(&response, expected_id)?;
    let sequence = match &response.outcome {
        Outcome::Success(value) => Some(stream_boundary(value, &request.request)?),
        Outcome::Error(_) => None,
    };
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if json {
        writeln!(
            output,
            "{}",
            serde_json::to_string(&response).map_err(Error::Serialize)?
        )
        .map_err(Error::Io)?;
    } else if identify {
        writeln!(output, "Use a physical input device; press Ctrl+C to stop.")
            .map_err(Error::Io)?;
    } else if let Outcome::Success(value) = &response.outcome {
        writeln!(
            output,
            "{}",
            serde_json::to_string_pretty(value).map_err(Error::Serialize)?
        )
        .map_err(Error::Io)?;
    }
    output.flush().map_err(Error::Io)?;
    if let Outcome::Error(error) = &response.outcome {
        return Err(server_error(error.clone()));
    }
    stream.set_read_timeout(None).map_err(Error::Io)?;
    let mut sequence = sequence.ok_or_else(|| {
        Error::Protocol("successful stream response has no sequence boundary".to_owned())
    })?;

    loop {
        let Some(frame) = reader.next(&mut stream, MAX_EVENT_BYTES)? else {
            return Ok(());
        };
        let event = decode_event(&frame).map_err(Error::Frame)?;
        if event.version != sweets_ipc::PROTOCOL_VERSION || event.sequence <= sequence {
            return Err(Error::Protocol(
                "event version or sequence is not monotonic".to_owned(),
            ));
        }
        sequence = event.sequence;
        let shutdown = matches!(&event.event, EventKind::Shutdown);
        if identify && matches!(event.event, EventKind::InputActivity(_)) {
            super::identify::print_current(path, json, &mut output)?;
        } else if json {
            writeln!(
                output,
                "{}",
                serde_json::to_string(&event).map_err(Error::Serialize)?
            )
            .map_err(Error::Io)?;
        } else {
            writeln!(
                output,
                "{}",
                serde_json::to_string(&event.event).map_err(Error::Serialize)?
            )
            .map_err(Error::Io)?;
        }
        output.flush().map_err(Error::Io)?;
        if shutdown {
            return Ok(());
        }
    }
}

fn stream_boundary(value: &ResponseData, request: &RequestKind) -> Result<u64, Error> {
    match (value, request) {
        (ResponseData::Subscribed(ack), RequestKind::Subscribe(subscription))
            if ack.filters == subscription.filters =>
        {
            Ok(ack.sequence)
        }
        (ResponseData::Resumed(ack), RequestKind::ResumeEvents(query))
            if ack.after == query.after && ack.filters == query.filters =>
        {
            if ack.after > ack.sequence {
                return Err(Error::Protocol(
                    "event resume boundary precedes its requested sequence".to_owned(),
                ));
            }
            if ack.status == EventResumeStatus::TooOld && !ack.events.is_empty() {
                return Err(Error::Protocol(
                    "too-old event resume acknowledgment contains replay events".to_owned(),
                ));
            }
            if ack.status == EventResumeStatus::Replayed {
                let mut previous = ack.after;
                for event in &ack.events {
                    if event.version != sweets_ipc::PROTOCOL_VERSION
                        || event.sequence <= previous
                        || event.sequence > ack.sequence
                        || !ack.filters.contains(&event.event.filter())
                    {
                        return Err(Error::Protocol(
                            "event resume replay is outside its ordered boundary".to_owned(),
                        ));
                    }
                    previous = event.sequence;
                }
            }
            Ok(ack.sequence)
        }
        _ => Err(Error::Protocol(
            "server did not return the requested stream acknowledgment".to_owned(),
        )),
    }
}

#[derive(Default)]
struct FrameReader {
    bytes: Vec<u8>,
}

impl FrameReader {
    fn next(&mut self, stream: &mut UnixStream, limit: usize) -> Result<Option<Vec<u8>>, Error> {
        loop {
            if let Some(newline) = self.bytes.iter().position(|byte| *byte == b'\n') {
                if newline + 1 > limit {
                    return Err(Error::Protocol(
                        "incoming frame exceeds its limit".to_owned(),
                    ));
                }
                return Ok(Some(self.bytes.drain(..=newline).collect()));
            }
            if self.bytes.len() >= limit {
                return Err(Error::Protocol(
                    "incoming frame exceeds its limit".to_owned(),
                ));
            }
            let mut input = [0_u8; 4096];
            match stream.read(&mut input).map_err(Error::Io)? {
                0 if self.bytes.is_empty() => return Ok(None),
                0 => {
                    return Err(Error::Protocol(
                        "subscription ended with a partial frame".to_owned(),
                    ));
                }
                read => self.bytes.extend_from_slice(&input[..read]),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{
        Event, EventFilter, EventKind, EventReplayQuery, EventResumeAck, EventResumeStatus,
        FocusEvent, PROTOCOL_VERSION, RequestKind, ResponseData, WindowId,
    };

    use super::stream_boundary;

    #[test]
    fn resume_ack_validates_replay_and_typed_recovery_boundaries() {
        let request = RequestKind::ResumeEvents(EventReplayQuery {
            after: 7,
            filters: vec![EventFilter::Focus],
        });
        let replayed = ResponseData::Resumed(EventResumeAck {
            after: 7,
            sequence: 9,
            filters: vec![EventFilter::Focus],
            status: EventResumeStatus::Replayed,
            events: vec![focus_event(8), focus_event(9)],
        });
        assert_eq!(
            stream_boundary(&replayed, &request).expect("valid replay"),
            9
        );

        let too_old = ResponseData::Resumed(EventResumeAck {
            after: 7,
            sequence: 10,
            filters: vec![EventFilter::Focus],
            status: EventResumeStatus::TooOld,
            events: Vec::new(),
        });
        assert_eq!(
            stream_boundary(&too_old, &request).expect("typed recovery"),
            10
        );
    }

    #[test]
    fn resume_ack_rejects_raced_or_mismatched_replay() {
        let request = RequestKind::ResumeEvents(EventReplayQuery {
            after: 7,
            filters: vec![EventFilter::Focus],
        });
        for invalid in [
            EventResumeAck {
                after: 7,
                sequence: 8,
                filters: vec![EventFilter::Focus],
                status: EventResumeStatus::Replayed,
                events: vec![focus_event(9)],
            },
            EventResumeAck {
                after: 7,
                sequence: 9,
                filters: vec![EventFilter::Workspace],
                status: EventResumeStatus::TooOld,
                events: Vec::new(),
            },
            EventResumeAck {
                after: 7,
                sequence: 9,
                filters: vec![EventFilter::Focus],
                status: EventResumeStatus::Replayed,
                events: vec![focus_event(8), focus_event(8)],
            },
            EventResumeAck {
                after: 7,
                sequence: 9,
                filters: vec![EventFilter::Focus],
                status: EventResumeStatus::TooOld,
                events: vec![focus_event(8)],
            },
        ] {
            assert!(stream_boundary(&ResponseData::Resumed(invalid), &request).is_err());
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
