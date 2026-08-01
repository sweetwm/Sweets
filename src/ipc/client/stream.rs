use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

use sweets_ipc::{
    EventKind, MAX_EVENT_BYTES, MAX_RESPONSE_BYTES, Outcome, Request, decode_event,
    decode_response, encode_request,
};

use super::{Error, connect, server_error, validate_response};

pub(super) fn subscribe(path: &PathBuf, request: Request, json: bool) -> Result<(), Error> {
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
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if json {
        writeln!(
            output,
            "{}",
            serde_json::to_string(&response).map_err(Error::Serialize)?
        )
        .map_err(Error::Io)?;
    } else if let Outcome::Success(value) = &response.outcome {
        writeln!(
            output,
            "{}",
            serde_json::to_string_pretty(value).map_err(Error::Serialize)?
        )
        .map_err(Error::Io)?;
    }
    if let Outcome::Error(error) = &response.outcome {
        return Err(server_error(error.clone()));
    }
    stream.set_read_timeout(None).map_err(Error::Io)?;
    let mut sequence = match response.outcome {
        Outcome::Success(sweets_ipc::ResponseData::Subscribed(ack)) => ack.sequence,
        _ => {
            return Err(Error::Protocol(
                "server did not return a subscription acknowledgment".to_owned(),
            ));
        }
    };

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
        if json {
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
