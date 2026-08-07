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
        Action, AdaptiveSyncMode, BatchItemData, BatchItemOutcome, BatchItemResult, BatchQuery,
        BatchQueryItem, BatchResult, ErrorCode, FocusedResize, FrameClockSnapshot,
        InputCapabilities, InputId, InputSettings, InputSnapshot, IpcError, LayoutKind,
        MasterPosition, ModeSnapshot, Outcome, OutputId, OutputSnapshot, PROTOCOL_VERSION, Request,
        RequestKind, ResizeAxis, ResizeDirection, Response, ResponseData, Transform, ViewId,
        ViewOutput, WorkspaceId, WorkspaceSelector, WorkspaceSnapshot,
    };

    use super::{FrameDecoder, FrameError, decode_response, encode_request, encode_response};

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

        let malformed = br#"{"version":15,"id":9,"request":{"action":{"resize_focused":{"axis":"vertical","direction":"shrink","unexpected":true}}}}"#;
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

        let malformed = br#"{"version":15,"id":10,"request":{"action":{"move_view_to_output_id":{"view":42,"output":"DP-2","unexpected":true}}}}"#;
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
            Request {
                version: PROTOCOL_VERSION,
                id: 14,
                request: RequestKind::Input(InputId("event7".to_owned())),
            },
            Request {
                version: PROTOCOL_VERSION,
                id: 15,
                request: RequestKind::Frame(OutputId("DP-2".to_owned())),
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

    #[test]
    fn targeted_input_and_frame_responses_round_trip() {
        let input = InputSnapshot {
            id: InputId("event7".to_owned()),
            name: "Pointer".to_owned(),
            syspath: None,
            capabilities: InputCapabilities {
                keyboard: false,
                pointer: true,
                touch: false,
                tablet_tool: false,
                tablet_pad: false,
                gesture: false,
                switch: false,
            },
            touchpad: false,
            switches: Vec::new(),
            matched_selectors: Vec::new(),
            supported_settings: Vec::new(),
            effective: InputSettings::default(),
            unsupported_settings: Vec::new(),
            warnings: Vec::new(),
        };
        let frame = FrameClockSnapshot {
            output: OutputId("DP-2".to_owned()),
            active: true,
            adaptive_sync: false,
            refresh_interval_ns: 16_666_667,
            last_submitted_ns: None,
            last_presented_ns: None,
            last_presentation_sequence: None,
            next_presentation_ns: 16_666_667,
            callback_sequence: 0,
            submissions: 0,
            presentations: 0,
            estimated_cycles: 0,
            callbacks_sent: 0,
            fifo_barriers_signaled: 0,
            commit_timers_signaled: 0,
        };
        for response in [
            Response::success(16, ResponseData::Input(input)),
            Response::success(17, ResponseData::Frame(frame)),
        ] {
            let encoded = encode_response(&response)
                .unwrap_or_else(|error| panic!("targeted response must serialize: {error}"));
            assert_eq!(
                decode_response(&encoded)
                    .unwrap_or_else(|error| panic!("targeted response must decode: {error}")),
                response
            );
        }
    }

    #[test]
    fn batch_query_and_mixed_item_outcomes_round_trip() {
        let workspace = WorkspaceSelector {
            number: WorkspaceId(3),
            output: Some(OutputId("DP-2".to_owned())),
        };
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 14,
            request: RequestKind::Batch(BatchQuery {
                items: vec![
                    BatchQueryItem::View(ViewId(42)),
                    BatchQueryItem::Output(OutputId("DP-2".to_owned())),
                    BatchQueryItem::Workspace(workspace.clone()),
                ],
            }),
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("batch query must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("batch query must decode: {error}")),
            Some(request)
        );

        let response = Response::success(
            14,
            ResponseData::Batch(BatchResult {
                items: vec![
                    BatchItemResult {
                        query: BatchQueryItem::Workspace(workspace),
                        outcome: BatchItemOutcome::Success(BatchItemData::Workspace(
                            WorkspaceSnapshot {
                                id: WorkspaceId(3),
                                output: Some(OutputId("DP-2".to_owned())),
                                active: true,
                                layout: LayoutKind::Grid,
                                master_position: MasterPosition::Top,
                            },
                        )),
                    },
                    BatchItemResult {
                        query: BatchQueryItem::View(ViewId(999)),
                        outcome: BatchItemOutcome::Error(IpcError::new(
                            ErrorCode::NotFound,
                            "mapped view ID was not found",
                        )),
                    },
                ],
            }),
        );
        let encoded = encode_response(&response)
            .unwrap_or_else(|error| panic!("batch response must serialize: {error}"));
        assert_eq!(
            decode_response(&encoded)
                .unwrap_or_else(|error| panic!("batch response must decode: {error}")),
            response
        );
        assert!(matches!(response.outcome, Outcome::Success(_)));

        let malformed =
            br#"{"version":15,"id":14,"request":{"batch":{"items":[],"unexpected":true}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        let malformed_item = br#"{"version":15,"id":14,"request":{"batch":{"items":[{"type":"view","target":42,"unexpected":true}]}}}"#;
        let mut framed = malformed_item.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));
    }

    #[test]
    fn maximum_batch_cost_stays_inside_the_response_frame() {
        let escaped = "\0".repeat(crate::MAX_STRING_BYTES);
        let mode = ModeSnapshot {
            size: (i32::MAX, i32::MAX),
            refresh_millihertz: i32::MAX,
            preferred: true,
        };
        let output = OutputSnapshot {
            id: OutputId(escaped.clone()),
            description: escaped.clone(),
            make: escaped.clone(),
            model: escaped.clone(),
            serial_number: escaped.clone(),
            physical_size_mm: (i32::MAX, i32::MAX),
            modes: vec![mode; crate::MAX_MODES_PER_OUTPUT],
            enabled: true,
            powered: true,
            current_mode: mode,
            position: (i32::MIN, i32::MIN),
            scale: f64::MAX,
            transform: Transform::Flipped270,
            adaptive_sync_supported: true,
            adaptive_sync_mode: AdaptiveSyncMode::OnDemand,
            adaptive_sync: true,
            gamma_supported: true,
        };
        let output_items = (0..(crate::MAX_BATCH_COST / crate::BATCH_OUTPUT_COST))
            .map(|_| BatchItemResult {
                query: BatchQueryItem::Output(output.id.clone()),
                outcome: BatchItemOutcome::Success(BatchItemData::Output(output.clone())),
            })
            .collect();
        let output_response = Response::success(
            15,
            ResponseData::Batch(BatchResult {
                items: output_items,
            }),
        );
        let encoded = encode_response(&output_response)
            .expect("maximum-cost escaped output batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);

        let workspace_items = (0..crate::MAX_BATCH_ITEMS)
            .map(|index| {
                let selector = WorkspaceSelector {
                    number: WorkspaceId((index % 10 + 1) as u8),
                    output: Some(OutputId(escaped.clone())),
                };
                BatchItemResult {
                    query: BatchQueryItem::Workspace(selector.clone()),
                    outcome: BatchItemOutcome::Success(BatchItemData::Workspace(
                        WorkspaceSnapshot {
                            id: selector.number,
                            output: selector.output,
                            active: true,
                            layout: LayoutKind::Dwindle,
                            master_position: MasterPosition::Bottom,
                        },
                    )),
                }
            })
            .collect();
        let workspace_response = Response::success(
            16,
            ResponseData::Batch(BatchResult {
                items: workspace_items,
            }),
        );
        let encoded = encode_response(&workspace_response)
            .expect("maximum-cost escaped workspace batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);
    }
}
