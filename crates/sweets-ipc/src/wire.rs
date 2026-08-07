use std::{error::Error, fmt};

use crate::{Event, MAX_EVENT_BYTES, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, Request, Response};

#[derive(Debug, Default)]
/// Incrementally decodes one bounded newline-delimited [`Request`].
pub struct FrameDecoder {
    bytes: Vec<u8>,
}

impl FrameDecoder {
    /// Creates an empty one-frame decoder.
    pub fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(4096),
        }
    }

    /// Adds bytes and returns a request once its terminating newline arrives.
    pub fn push(&mut self, input: &[u8]) -> Result<Option<Request>, FrameError> {
        let Some(new_len) = self.bytes.len().checked_add(input.len()) else {
            return Err(FrameError::TooLarge);
        };
        if new_len > MAX_REQUEST_BYTES {
            return Err(FrameError::TooLarge);
        }
        self.bytes.extend_from_slice(input);
        let Some(newline) = self.bytes.iter().position(|byte| *byte == b'\n') else {
            return Ok(None);
        };
        if self.bytes[newline + 1..]
            .iter()
            .any(|byte| !byte.is_ascii_whitespace())
        {
            return Err(FrameError::TrailingData);
        }
        let request =
            serde_json::from_slice(&self.bytes[..newline]).map_err(FrameError::InvalidJson)?;
        Ok(Some(request))
    }
}

/// Serializes one bounded newline-terminated request frame.
pub fn encode_request(request: &Request) -> Result<Vec<u8>, FrameError> {
    encode(request, MAX_REQUEST_BYTES)
}

/// Serializes one bounded newline-terminated response frame.
pub fn encode_response(response: &Response) -> Result<Vec<u8>, FrameError> {
    encode(response, MAX_RESPONSE_BYTES)
}

/// Serializes one bounded newline-terminated event frame.
pub fn encode_event(event: &Event) -> Result<Vec<u8>, FrameError> {
    encode(event, MAX_EVENT_BYTES)
}

/// Decodes one complete response, with or without its terminating newline.
pub fn decode_response(line: &[u8]) -> Result<Response, FrameError> {
    if line.len() > MAX_RESPONSE_BYTES {
        return Err(FrameError::TooLarge);
    }
    let frame = line.strip_suffix(b"\n").unwrap_or(line);
    serde_json::from_slice(frame).map_err(FrameError::InvalidJson)
}

/// Decodes one complete event, with or without its terminating newline.
pub fn decode_event(line: &[u8]) -> Result<Event, FrameError> {
    if line.len() > MAX_EVENT_BYTES {
        return Err(FrameError::TooLarge);
    }
    let frame = line.strip_suffix(b"\n").unwrap_or(line);
    serde_json::from_slice(frame).map_err(FrameError::InvalidJson)
}

fn encode<T: serde::Serialize>(value: &T, limit: usize) -> Result<Vec<u8>, FrameError> {
    let mut encoded = serde_json::to_vec(value).map_err(FrameError::InvalidJson)?;
    if encoded.len() >= limit {
        return Err(FrameError::TooLarge);
    }
    encoded.push(b'\n');
    Ok(encoded)
}

#[derive(Debug)]
/// A framing, size, or JSON schema failure.
pub enum FrameError {
    TooLarge,
    TrailingData,
    InvalidJson(serde_json::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(formatter, "IPC frame exceeds its size limit"),
            Self::TrailingData => write!(formatter, "IPC connection contains more than one frame"),
            Self::InvalidJson(error) => write!(formatter, "invalid IPC JSON: {error}"),
        }
    }
}

impl Error for FrameError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidJson(error) => Some(error),
            Self::TooLarge | Self::TrailingData => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        Action, FocusedResize, OutputId, PROTOCOL_VERSION, Request, RequestKind, ResizeAxis,
        ResizeDirection, ViewId, ViewOutput, WorkspaceId, WorkspaceSelector,
    };

    use super::{FrameDecoder, FrameError, encode_request};

    #[test]
    fn decoder_bounds_partial_frames_and_rejects_unknown_fields() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 7,
            request: RequestKind::Outputs,
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("request must serialize: {error}"));
        let split = encoded.len() / 2;
        let mut decoder = FrameDecoder::new();
        assert!(
            decoder
                .push(&encoded[..split])
                .unwrap_or_else(|error| panic!("partial frame must be accepted: {error}"))
                .is_none()
        );
        assert_eq!(
            decoder
                .push(&encoded[split..])
                .unwrap_or_else(|error| panic!("complete frame must decode: {error}")),
            Some(request)
        );

        let mut decoder = FrameDecoder::new();
        let unknown = br#"{"version":1,"id":1,"request":{"type":"outputs"},"unexpected":true}"#;
        let mut framed = unknown.to_vec();
        framed.push(b'\n');
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        let mut decoder = FrameDecoder::new();
        let action_unknown = br#"{"version":1,"id":1,"request":{"action":{"output_power":{"output":"DP-1","powered":true,"unexpected":true}}}}"#;
        let mut framed = action_unknown.to_vec();
        framed.push(b'\n');
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        let mut decoder = FrameDecoder::new();
        let nested_unknown =
            br#"{"version":1,"id":1,"request":{"type":"outputs","unexpected":true}}"#;
        let mut framed = nested_unknown.to_vec();
        framed.push(b'\n');
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&vec![b'x'; crate::MAX_REQUEST_BYTES + 1]),
            Err(FrameError::TooLarge)
        ));
    }

    #[test]
    fn typed_layout_action_round_trips_and_rejects_extra_fields() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 9,
            request: RequestKind::Action(Action::ResizeFocused(FocusedResize {
                axis: ResizeAxis::Vertical,
                direction: ResizeDirection::Shrink,
            })),
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("layout action must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("layout action must decode: {error}")),
            Some(request)
        );

        let malformed = br#"{"version":13,"id":9,"request":{"action":{"resize_focused":{"axis":"vertical","direction":"shrink","unexpected":true}}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));
    }

    #[test]
    fn targeted_output_id_is_typed_and_rejects_extra_fields() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 10,
            request: RequestKind::Action(Action::MoveViewToOutputId(ViewOutput {
                view: ViewId(42),
                output: OutputId("DP-2".to_owned()),
            })),
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("targeted action must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("targeted action must decode: {error}")),
            Some(request)
        );

        let malformed = br#"{"version":13,"id":10,"request":{"action":{"move_view_to_output_id":{"view":42,"output":"DP-2","unexpected":true}}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));
    }

    #[test]
    fn targeted_queries_round_trip_typed_ids() {
        for request in [
            Request {
                version: PROTOCOL_VERSION,
                id: 11,
                request: RequestKind::Output(OutputId("DP-2".to_owned())),
            },
            Request {
                version: PROTOCOL_VERSION,
                id: 12,
                request: RequestKind::View(ViewId(42)),
            },
            Request {
                version: PROTOCOL_VERSION,
                id: 13,
                request: RequestKind::Workspace(WorkspaceSelector {
                    number: WorkspaceId(3),
                    output: Some(OutputId("DP-2".to_owned())),
                }),
            },
        ] {
            let encoded = encode_request(&request)
                .unwrap_or_else(|error| panic!("targeted query must serialize: {error}"));
            let mut decoder = FrameDecoder::new();
            assert_eq!(
                decoder
                    .push(&encoded)
                    .unwrap_or_else(|error| panic!("targeted query must decode: {error}")),
                Some(request)
            );
        }
    }
}
