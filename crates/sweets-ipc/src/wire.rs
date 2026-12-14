use std::{error::Error, fmt};

use crate::{Event, MAX_EVENT_BYTES, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, Request, Response};

#[derive(Debug, Default)]
/// incrementally decodes one bounded newline-delimited [`Request`].
pub struct FrameDecoder {
    bytes: Vec<u8>,
}

impl FrameDecoder {
    /// creates an empty one-frame decoder.
    pub fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(4096),
        }
    }

    /// adds bytes and returns a request once its terminating newline arrives.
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

/// serializes one bounded newline-terminated request frame.
pub fn encode_request(request: &Request) -> Result<Vec<u8>, FrameError> {
    encode(request, MAX_REQUEST_BYTES)
}

/// serializes one bounded newline-terminated response frame.
pub fn encode_response(response: &Response) -> Result<Vec<u8>, FrameError> {
    encode(response, MAX_RESPONSE_BYTES)
}

/// serializes one bounded newline-terminated event frame.
pub fn encode_event(event: &Event) -> Result<Vec<u8>, FrameError> {
    encode(event, MAX_EVENT_BYTES)
}

/// decodes one complete response, with or without its terminating newline.
pub fn decode_response(line: &[u8]) -> Result<Response, FrameError> {
    if line.len() > MAX_RESPONSE_BYTES {
        return Err(FrameError::TooLarge);
    }
    let frame = line.strip_suffix(b"\n").unwrap_or(line);
    serde_json::from_slice(frame).map_err(FrameError::InvalidJson)
}

/// decodes one complete event, with or without its terminating newline.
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
/// a framing, size, or JSON schema failure.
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
        AccelProfile, Action, AdaptiveSyncMode, BatchItemData, BatchItemOutcome, BatchItemResult,
        BatchQuery, BatchQueryItem, BatchResult, BindingSnapshot, BindsSnapshot, ClickMethod,
        ErrorCode, Event, EventFilter, EventKind, EventReplay, EventReplayQuery, EventResumeAck,
        EventResumeStatus, FocusEvent, FocusedResize, FrameClockSnapshot, InputCapabilities,
        InputEnabled, InputId, InputSettings, InputSnapshot, IpcError, LayerAppearanceSnapshot,
        LayerBlurMode, LayerBlurPolicy, LayerGeometrySnapshot, LayerId, LayerKeyboardInteractivity,
        LayerKind, LayerSnapshot, LayoutKind, MasterPosition, ModeSnapshot, Outcome, OutputId,
        OutputSnapshot, PROTOCOL_VERSION, PointerSnapshot, Request, RequestKind, ResizeAxis,
        ResizeDirection, Response, ResponseData, ScrollFactor, ScrollMethod, TapButtonMap,
        Transform, WindowId, WindowOutput, WorkspaceId, WorkspaceSelector, WorkspaceSnapshot,
    };

    use super::{FrameDecoder, FrameError, decode_response, encode_request, encode_response};

    fn input_snapshot(id: &str) -> InputSnapshot {
        InputSnapshot {
            id: InputId(id.to_owned()),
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
        }
    }

    fn frame_snapshot(output: &str) -> FrameClockSnapshot {
        FrameClockSnapshot {
            output: OutputId(output.to_owned()),
            active: true,
            adaptive_sync: false,
            max_render_time_ns: Some(3_000_000),
            effective_render_time_ns: None,
            render_deadline_status: crate::RenderDeadlineStatus::AdaptiveSync,
            render_deadline_ns: None,
            delayed_frames: 0,
            render_deadline_misses: 0,
            refresh_interval_ns: 16_666_667,
            last_submitted_ns: None,
            last_presented_ns: None,
            last_presentation_sequence: None,
            next_presentation_ns: 16_666_667,
            callback_sequence: 0,
            submissions: 0,
            presentations: 0,
            primary_plane: Some(crate::PrimaryPlane::DirectScanout),
            cursor_plane: Some(crate::CursorPlane::Software),
            direct_scanout_frames: Some(u64::MAX),
            estimated_cycles: 0,
            callbacks_sent: 0,
            fifo_barriers_signaled: 0,
            tearing: Default::default(),
            commit_timers_signaled: 0,
        }
    }

    fn layer_snapshot(namespace: &str) -> LayerSnapshot {
        LayerSnapshot {
            id: LayerId(7),
            namespace: namespace.to_owned(),
            layer: LayerKind::Bottom,
            mapped: true,
            requested_output: OutputId("DP-2".to_owned()),
            explicit_output: false,
            output: Some(OutputId("DP-2".to_owned())),
            geometry: Some(LayerGeometrySnapshot {
                position: (0, 0),
                size: (2560, 34),
            }),
            keyboard_interactivity: LayerKeyboardInteractivity::None,
            appearance: LayerAppearanceSnapshot {
                opacity: 0.92,
                blur_policy: LayerBlurPolicy::Force,
                blur_mode: LayerBlurMode::Optimized,
                blur_mode_overridden: true,
                blur_ignore_alpha: Some(0.35),
                global_blur_enabled: true,
                client_blur_requested: false,
                blur_effect_requested: true,
            },
        }
    }

    #[test]
    fn binding_mode_actions_preserve_exact_names_and_require_string_targets() {
        for name in ["resize", "Resize", "default", ""] {
            let request = Request {
                version: PROTOCOL_VERSION,
                id: 9,
                request: RequestKind::Action(Action::SetBindingMode(name.to_owned())),
            };
            let encoded = encode_request(&request).expect("mode action should encode");
            assert_eq!(
                FrameDecoder::new()
                    .push(&encoded)
                    .expect("mode action should decode"),
                Some(request)
            );
        }
        for target in ["null", "3", "{}", "[]"] {
            let frame = serde_json::json!({
                "version": PROTOCOL_VERSION,
                "id": 9,
                "request": {"action": {"set_binding_mode":
                    serde_json::from_str::<serde_json::Value>(target).expect("valid JSON")}},
            })
            .to_string()
                + "\n";
            assert!(FrameDecoder::new().push(frame.as_bytes()).is_err());
        }
    }

    #[test]
    fn keyboard_frames_reject_unknown_state_fields_and_retain_tracking_and_group() {
        for target in [
            crate::KeyboardLayoutTarget::Index(0),
            crate::KeyboardLayoutTarget::Index(u32::MAX),
            crate::KeyboardLayoutTarget::Cycle(crate::CycleDirection::Previous),
        ] {
            let request = Request {
                version: PROTOCOL_VERSION,
                id: 2,
                request: RequestKind::Action(crate::Action::SetKeyboardLayout(target)),
            };
            let encoded = encode_request(&request).expect("layout action should encode");
            assert_eq!(
                FrameDecoder::new()
                    .push(&encoded)
                    .expect("layout action should decode"),
                Some(request)
            );
        }
        let response = Response::success(
            1,
            crate::ResponseData::Keyboard(crate::KeyboardSnapshot {
                layouts: vec!["English (US)".to_owned(), "Latvian".to_owned()],
                active_layout: 1,
                track_layout: crate::KeyboardTrackLayout::Window,
            }),
        );
        let encoded = encode_response(&response).expect("keyboard response should encode");
        assert_eq!(
            decode_response(&encoded).expect("keyboard response should decode"),
            response
        );
        let extra = String::from_utf8(encoded)
            .expect("wire JSON is UTF-8")
            .replace(
                "\"active_layout\":1",
                "\"active_layout\":1,\"unexpected\":true",
            );
        assert!(matches!(
            decode_response(extra.as_bytes()),
            Err(FrameError::InvalidJson(_))
        ));
        let event = Event {
            version: PROTOCOL_VERSION,
            sequence: 2,
            event: crate::EventKind::Keyboard,
        };
        let encoded = super::encode_event(&event).expect("keyboard event should encode");
        assert_eq!(
            super::decode_event(&encoded).expect("keyboard event should decode"),
            event
        );
    }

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

        let malformed = br#"{"version":23,"id":9,"request":{"action":{"resize_focused":{"axis":"vertical","direction":"shrink","unexpected":true}}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));
    }

    #[test]
    fn status_round_trip_requires_effective_shortcut_inhibition_and_routes_its_event() {
        for inhibited in [false, true] {
            let response = Response::success(
                52,
                ResponseData::Status(crate::StatusSnapshot {
                    overview: crate::OverviewSnapshot {
                        open: false,
                        owns_input: false,
                    },
                    gaming_mode: false,
                    selected_output: inhibited.then(|| crate::OutputId("DP-2".to_owned())),
                    binding_mode: None,
                    shortcuts_inhibited: inhibited,
                    locked: crate::LockSnapshot { active: false },
                    backend: crate::BackendSnapshot {
                        kind: "headless".to_owned(),
                        rendering_active: true,
                        runtime_output_override: true,
                    },
                    explicit_sync: crate::ExplicitSyncSnapshot {
                        supported: false,
                        effective: false,
                        pending_acquire_waits: 0,
                        acquire_wait_limit: 64,
                        waits_registered: 0,
                        waits_completed: 0,
                        degraded_failures: 0,
                    },
                }),
            );
            let encoded = encode_response(&response).expect("status must serialize");
            assert_eq!(
                decode_response(&encoded).expect("status must decode"),
                response
            );
            let mut missing: serde_json::Value =
                serde_json::from_slice(&encoded).expect("encoded response must be JSON");
            assert_eq!(
                missing["outcome"]["value"]["data"].get("selected_output"),
                Some(&if inhibited {
                    serde_json::json!("DP-2")
                } else {
                    serde_json::Value::Null
                })
            );
            missing["outcome"]["value"]["data"]
                .as_object_mut()
                .expect("status data must be an object")
                .remove("shortcuts_inhibited");
            assert!(
                decode_response(&serde_json::to_vec(&missing).expect("JSON must serialize"))
                    .is_err()
            );
        }
        let event = Event {
            version: PROTOCOL_VERSION,
            sequence: 1,
            event: EventKind::Status,
        };
        assert_eq!(event.event.filter(), EventFilter::Status);
        let encoded = serde_json::to_value(&event).expect("status event must serialize");
        assert_eq!(encoded["event"], serde_json::json!({"type": "status"}));
        assert_eq!(
            serde_json::from_value::<Event>(encoded).expect("status event must decode"),
            event
        );
    }

    #[test]
    fn a_full_capture_list_fits_with_escaped_output_ids() {
        let captures = (1..=crate::MAX_CAPTURES)
            .map(|id| crate::CaptureSnapshot {
                id: id as u64,
                target: crate::CaptureTarget::Output(crate::OutputId(
                    "\0".repeat(crate::MAX_STRING_BYTES),
                )),
                protocol: crate::CaptureProtocol::WlrScreencopy,
                continuing: Some(true),
                pid: Some(i32::MAX),
            })
            .collect();
        let response = Response::success(1, ResponseData::Captures(captures));
        let encoded = encode_response(&response).expect("capture list fits in a response");
        assert_eq!(
            decode_response(&encoded).expect("capture list decodes"),
            response
        );
    }

    #[test]
    fn config_source_graphs_fit_the_frame_with_worst_case_escaping() {
        let source = crate::ConfigSourceSnapshot {
            path: "\u{1}".repeat(crate::MAX_CONFIG_SOURCE_PATH_BYTES),
            canonical: Some("\u{1}".repeat(crate::MAX_CONFIG_SOURCE_PATH_BYTES)),
            retry_on_creation: true,
            paths_truncated: false,
        };
        let snapshot = crate::ConfigSnapshot {
            path: "\u{1}".repeat(crate::MAX_STRING_BYTES),
            origin: crate::ConfigOrigin::File,
            generation: 8,
            accepted_generation: Some(7),
            reload_pending: false,
            last_error: Some("\u{1}".repeat(crate::MAX_STRING_BYTES)),
            rule_count: 0,
            window_rules_changed: false,
            visible_desktop_changed: false,
            sources: vec![source.clone(); crate::MAX_CONFIG_SOURCES],
            sources_truncated: false,
            failed_sources: vec![source; crate::MAX_CONFIG_SOURCES],
            failed_sources_truncated: true,
            watch: crate::ConfigWatchSnapshot {
                coverage: crate::ConfigWatchCoverage::Partial,
                poll_interval_seconds: Some(5),
            },
        };
        let response = Response::success(1, ResponseData::Config(snapshot));
        let encoded = encode_response(&response).expect("bounded graphs must fit the frame");
        assert_eq!(
            decode_response(&encoded).expect("graphs must decode"),
            response
        );
        let mut missing: serde_json::Value = serde_json::from_slice(&encoded).expect("valid JSON");
        missing["outcome"]["value"]["data"]["watch"]
            .as_object_mut()
            .expect("watch object")
            .remove("coverage");
        assert!(decode_response(&serde_json::to_vec(&missing).expect("valid JSON")).is_err());
    }

    #[test]
    fn config_settings_round_trip_preserves_masked_values_and_absence() {
        let request = crate::Request {
            version: crate::PROTOCOL_VERSION,
            id: 4,
            request: crate::RequestKind::ConfigSettings,
        };
        let request_json = encode_request(&request).expect("settings request should serialize");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&request_json).expect("valid JSON"),
            serde_json::json!({"version": crate::PROTOCOL_VERSION, "id": 4, "request": "config_settings"}),
        );
        for settings in [
            serde_json::json!({
                "accepted_generation": 3,
                "managed_revision": "ab".repeat(32),
                "gaps": {
                    "inner": {"value": 14, "source": "user", "managed_value": 10},
                    "outer": {"value": {"top": 0, "bottom": 2, "left": 3, "right": 4}, "source": "installed", "managed_value": null},
                    "smart": {"value": false, "source": "builtin", "managed_value": null}
                },
                "border": {
                    "width": {"value": 6, "source": "user", "managed_value": 3},
                    "smart": {"value": false, "source": "builtin", "managed_value": null},
                    "focused": {"value": {"stops": ["#12345680", "#abcdef92"], "angle": 45, "space": "oklab", "span": "monitor"}, "source": "installed", "managed_value": null},
                    "unfocused": {"value": "#11223344", "source": "managed", "managed_value": "#11223344"},
                    "urgent": {"value": "#f7768eff", "source": "builtin", "managed_value": null},
                    "unresponsive": {"value": "#e0af68ff", "source": "builtin", "managed_value": null},
                    "pinned": {"value": null, "source": "builtin", "managed_value": null},
                    "above": {"value": "#123456ff", "source": "user", "managed_value": "#abcdef42"},
                    "captured": {"value": null, "source": "builtin", "managed_value": null}
                },
                "shadow": {
                    "enabled": {"value": true, "source": "installed", "managed_value": null},
                    "range": {"value": 20, "source": "user", "managed_value": 16},
                    "floating_only": {"value": false, "source": "managed", "managed_value": false},
                    "color": {"value": {"stops": ["#11223388", "#33445566"], "angle": 137, "space": "linear", "span": "window"}, "source": "managed", "managed_value": {"stops": ["#11223388", "#33445566"], "angle": 137, "space": "linear", "span": "window"}},
                    "color_inactive": {"value": null, "source": "builtin", "managed_value": null}
                }
            }),
            serde_json::Value::Null,
        ] {
            let payload = serde_json::json!({"type": "config_settings", "data": settings});
            let value =
                serde_json::from_value(payload.clone()).expect("settings fixture should decode");
            let response = Response::success(4, value);
            let response_json =
                encode_response(&response).expect("settings response should serialize");
            assert_eq!(
                decode_response(&response_json).expect("settings response should decode"),
                response
            );
            let encoded: serde_json::Value =
                serde_json::from_slice(&response_json).expect("valid JSON");
            assert_eq!(encoded["outcome"]["value"], payload);
        }
    }

    #[test]
    fn window_appearance_round_trip_preserves_policy_and_rejects_nested_unknown_fields() {
        let snapshot: crate::WindowAppearanceSnapshot = serde_json::from_value(serde_json::json!({
            "window": 42, "generation": 7, "identity": null,
            "visually_focused": true, "dragged": false, "gaming_mode": false,
            "opacity": {"focused": 0.8, "unfocused": 0.4, "dragged": null,
                "target": 0.8, "forced_opaque": false, "dim": 0.0},
            "blur": {"rule": null, "mode": "optimized", "global_enabled": true,
                "forced": false, "protocol_allowed": true},
            "border": {"width": 3, "rule_width": null,
                "colors": [[255,0,0,255],[0,0,255,255]], "angle": 90, "space": "oklab", "span": "monitor",
                "corner_radius": null},
            "shadow": {"rule": false, "global_enabled": true, "effective": null}
        }))
        .expect("appearance fixture should decode");
        let response = Response::success(1, ResponseData::WindowAppearance(Box::new(snapshot)));
        let encoded = encode_response(&response).expect("appearance should serialize");
        assert_eq!(
            decode_response(&encoded).expect("appearance should decode"),
            response
        );
        let mut unexpected: serde_json::Value =
            serde_json::from_slice(&encoded).expect("encoded appearance should be JSON");
        unexpected["outcome"]["value"]["data"]["border"]["unexpected"] = true.into();
        assert!(
            decode_response(
                &serde_json::to_vec(&unexpected).expect("malformed appearance should serialize")
            )
            .is_err()
        );
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 1,
            request: RequestKind::WindowAppearance(WindowId(42)),
        };
        assert_eq!(
            FrameDecoder::new()
                .push(&encode_request(&request).expect("appearance request should serialize"))
                .expect("request should decode"),
            Some(request)
        );
    }

    #[test]
    fn gaming_mode_actions_round_trip_as_typed_requests() {
        for action in [
            Action::SetGamingMode(true),
            Action::SetGamingMode(false),
            Action::ToggleGamingMode,
            Action::SetDebugDamage(true),
            Action::SetDebugDamage(false),
        ] {
            let request = Request {
                version: PROTOCOL_VERSION,
                id: 47,
                request: RequestKind::Action(action),
            };
            let encoded = encode_request(&request).expect("gaming mode action should serialize");
            assert_eq!(
                FrameDecoder::new()
                    .push(&encoded)
                    .expect("gaming mode action should decode"),
                Some(request)
            );
        }
    }

    #[test]
    fn targeted_output_id_is_typed_and_rejects_extra_fields() {
        let keep_number = Request {
            version: PROTOCOL_VERSION,
            id: 11,
            request: RequestKind::Action(Action::MoveToOutputKeepNumber(crate::Direction::Right)),
        };
        let encoded = encode_request(&keep_number).expect("keep-number action must serialize");
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .expect("keep-number action must decode"),
            Some(keep_number)
        );

        let request = Request {
            version: PROTOCOL_VERSION,
            id: 10,
            request: RequestKind::Action(Action::MoveWindowToOutputId(WindowOutput {
                window: WindowId(42),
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

        let malformed = br#"{"version":23,"id":10,"request":{"action":{"move_window_to_output_id":{"window":42,"output":"DP-2","unexpected":true}}}}"#;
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
                id: 10,
                request: RequestKind::Windows,
            },
            Request {
                version: PROTOCOL_VERSION,
                id: 11,
                request: RequestKind::Output(OutputId("DP-2".to_owned())),
            },
            Request {
                version: PROTOCOL_VERSION,
                id: 12,
                request: RequestKind::Window(WindowId(42)),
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
            Request {
                version: PROTOCOL_VERSION,
                id: 16,
                request: RequestKind::WindowRule(WindowId(42)),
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
    fn v23_rejects_removed_view_vocabulary() {
        for raw in [
            br#"{"version":23,"id":1,"request":"views"}"#.as_slice(),
            br#"{"version":23,"id":1,"request":{"view":42}}"#.as_slice(),
            br#"{"version":23,"id":1,"request":{"rule":42}}"#.as_slice(),
            br#"{"version":23,"id":1,"request":{"batch":{"items":[{"type":"view","target":42}]}}}"#
                .as_slice(),
            br#"{"version":23,"id":1,"request":{"subscribe":{"filters":["view"]}}}"#.as_slice(),
            br#"{"version":23,"id":1,"request":{"action":{"focus_view":42}}}"#.as_slice(),
        ] {
            let mut framed = raw.to_vec();
            framed.push(b'\n');
            let mut decoder = FrameDecoder::new();
            assert!(matches!(
                decoder.push(&framed),
                Err(FrameError::InvalidJson(_))
            ));
        }
    }

    #[test]
    fn targeted_input_and_frame_responses_round_trip() {
        for response in [
            Response::success(16, ResponseData::Input(Box::new(input_snapshot("event7")))),
            Response::success(17, ResponseData::Frame(Box::new(frame_snapshot("DP-2")))),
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
    fn layer_query_and_typed_snapshot_round_trip() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 22,
            request: RequestKind::Layers,
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("layer query must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("layer query must decode: {error}")),
            Some(request)
        );

        let response = Response::success(22, ResponseData::Layers(vec![layer_snapshot("waybar")]));
        let encoded = encode_response(&response)
            .unwrap_or_else(|error| panic!("layer response must serialize: {error}"));
        assert_eq!(
            decode_response(&encoded)
                .unwrap_or_else(|error| panic!("layer response must decode: {error}")),
            response
        );
        assert!(
            std::str::from_utf8(&encoded)
                .expect("layer response must be UTF-8")
                .contains("\"blur_policy\":\"force\"")
        );
        assert!(
            std::str::from_utf8(&encoded)
                .expect("layer response must be UTF-8")
                .contains("\"blur_ignore_alpha\":0.35")
        );
    }

    #[test]
    fn maximum_layer_snapshot_set_stays_inside_response_limit() {
        let namespace = "\\\"".repeat(crate::MAX_STRING_BYTES / 2);
        let layers = (0..crate::MAX_LAYERS)
            .map(|index| {
                let mut layer = layer_snapshot(&namespace);
                layer.id = LayerId(index as u64 + 1);
                layer.requested_output = OutputId(namespace.clone());
                layer.output = Some(OutputId(namespace.clone()));
                layer
            })
            .collect();
        let encoded = encode_response(&Response::success(23, ResponseData::Layers(layers)))
            .expect("maximum escaped layer response must serialize");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);
    }

    #[test]
    fn disjoint_maximum_layer_sets_fit_one_event() {
        let event = Event {
            version: crate::PROTOCOL_VERSION,
            sequence: u64::MAX,
            event: EventKind::Layer(crate::LayerEvent {
                layers: (0..2 * crate::MAX_LAYERS)
                    .map(|index| LayerId(u64::MAX - index as u64))
                    .collect(),
            }),
        };
        let encoded = crate::encode_event(&event).expect("bounded layer invalidation");
        assert_eq!(
            crate::decode_event(&encoded).expect("layer event roundtrip"),
            event
        );
    }

    #[test]
    fn maximum_binding_set_stays_inside_response_limit() {
        // every quote escapes to two bytes, the worst a sanitized field can do
        let escaped = |bytes: usize| "\"".repeat(bytes);
        let mode = "m".repeat(32);
        let binding = BindingSnapshot {
            context: crate::BindingContext::Desktop,
            trigger: "T".repeat(crate::MAX_BINDING_TRIGGER_BYTES),
            action: "cycle_master_position_reverse".to_owned(),
            argument: Some(escaped(crate::MAX_BINDING_ARGUMENT_BYTES)),
            description: Some(escaped(crate::MAX_BINDING_DESCRIPTION_BYTES)),
            allow_when_locked: false,
            allow_inhibiting: true,
            allow_extra_modifiers: false,
            layout_dependent: false,
            all_modes: false,
            repeating: false,
            on: crate::BindingEdge::Press,
            cooldown_ms: u16::MAX,
        };
        let snapshot = BindsSnapshot {
            mode: Some(mode.clone()),
            active_mode: Some(mode.clone()),
            modes: vec![mode; crate::MAX_BINDING_MODES],
            bindings: vec![binding; crate::MAX_BINDINGS],
        };
        let encoded = encode_response(&Response::success(24, ResponseData::Binds(snapshot)))
            .expect("maximum escaped binding set must serialize");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);
    }

    #[test]
    fn event_replay_and_too_old_error_round_trip() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 18,
            request: RequestKind::ReplayEvents(EventReplayQuery {
                after: 36,
                filters: vec![EventFilter::Focus, EventFilter::Workspace],
            }),
        };
        let encoded = encode_request(&request)
            .unwrap_or_else(|error| panic!("event replay request must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("event replay request must decode: {error}")),
            Some(request)
        );

        let response = Response::success(
            18,
            ResponseData::ReplayedEvents(EventReplay {
                after: 36,
                sequence: 37,
                filters: vec![EventFilter::Focus, EventFilter::Workspace],
                events: vec![Event {
                    version: PROTOCOL_VERSION,
                    sequence: 37,
                    event: EventKind::Focus(FocusEvent {
                        focused: Some(WindowId(42)),
                    }),
                }],
            }),
        );
        let encoded = encode_response(&response)
            .unwrap_or_else(|error| panic!("event replay response must serialize: {error}"));
        assert_eq!(
            decode_response(&encoded)
                .unwrap_or_else(|error| panic!("event replay response must decode: {error}")),
            response
        );

        let too_old = Response::error(
            19,
            IpcError::new(ErrorCode::TooOld, "event replay sequence is too old"),
        );
        let encoded = encode_response(&too_old)
            .unwrap_or_else(|error| panic!("too-old response must serialize: {error}"));
        assert_eq!(
            decode_response(&encoded)
                .unwrap_or_else(|error| panic!("too-old response must decode: {error}")),
            too_old
        );
        assert_eq!(ErrorCode::TooOld.as_str(), "too_old");

        let resume = Request {
            version: PROTOCOL_VERSION,
            id: 20,
            request: RequestKind::ResumeEvents(EventReplayQuery {
                after: 36,
                filters: vec![EventFilter::Focus],
            }),
        };
        let encoded = encode_request(&resume)
            .unwrap_or_else(|error| panic!("event resume request must serialize: {error}"));
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder
                .push(&encoded)
                .unwrap_or_else(|error| panic!("event resume request must decode: {error}")),
            Some(resume)
        );
        let malformed = br#"{"version":23,"id":20,"request":{"resume_events":{"after":36,"filters":["focus"],"unexpected":true}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        for (status, events) in [
            (
                EventResumeStatus::Replayed,
                vec![Event {
                    version: PROTOCOL_VERSION,
                    sequence: 37,
                    event: EventKind::Focus(FocusEvent {
                        focused: Some(WindowId(42)),
                    }),
                }],
            ),
            (EventResumeStatus::TooOld, Vec::new()),
        ] {
            let response = Response::success(
                20,
                ResponseData::Resumed(EventResumeAck {
                    after: 36,
                    sequence: 37,
                    filters: vec![EventFilter::Focus],
                    status,
                    events,
                }),
            );
            let encoded = encode_response(&response)
                .unwrap_or_else(|error| panic!("event resume response must serialize: {error}"));
            assert_eq!(
                decode_response(&encoded)
                    .unwrap_or_else(|error| panic!("event resume response must decode: {error}")),
                response
            );
        }
        let malformed_status = br#"{"version":23,"id":20,"outcome":{"status":"success","value":{"type":"resumed","data":{"after":36,"sequence":37,"filters":["focus"],"status":"too_old","events":[],"unexpected":true}}}}"#;
        assert!(matches!(
            decode_response(malformed_status),
            Err(FrameError::InvalidJson(_))
        ));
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
                    BatchQueryItem::Window(WindowId(42)),
                    BatchQueryItem::Output(OutputId("DP-2".to_owned())),
                    BatchQueryItem::Workspace(workspace.clone()),
                    BatchQueryItem::Input(InputId("event7".to_owned())),
                    BatchQueryItem::Frame(OutputId("DP-2".to_owned())),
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
                sequence: 37,
                items: vec![
                    BatchItemResult {
                        query: BatchQueryItem::Workspace(workspace),
                        outcome: BatchItemOutcome::Success(BatchItemData::Workspace(
                            WorkspaceSnapshot {
                                id: WorkspaceId(3),
                                output: Some(OutputId("DP-2".to_owned())),
                                active: true,
                                name: "work".to_owned(),
                                urgent: false,
                                layout: LayoutKind::Grid,
                                master_position: MasterPosition::Top,
                                open_as_floating: false,
                                windows: vec![WindowId(42)],
                            },
                        )),
                    },
                    BatchItemResult {
                        query: BatchQueryItem::Window(WindowId(999)),
                        outcome: BatchItemOutcome::Error(IpcError::new(
                            ErrorCode::NotFound,
                            "mapped window ID was not found",
                        )),
                    },
                    BatchItemResult {
                        query: BatchQueryItem::Input(InputId("event7".to_owned())),
                        outcome: BatchItemOutcome::Success(BatchItemData::Input(Box::new(
                            input_snapshot("event7"),
                        ))),
                    },
                    BatchItemResult {
                        query: BatchQueryItem::Frame(OutputId("DP-2".to_owned())),
                        outcome: BatchItemOutcome::Success(BatchItemData::Frame(Box::new(
                            frame_snapshot("DP-2"),
                        ))),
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
        assert!(
            std::str::from_utf8(&encoded)
                .expect("encoded batch response must be UTF-8")
                .contains("\"sequence\":37")
        );
        assert!(matches!(response.outcome, Outcome::Success(_)));

        let missing_sequence = br#"{"version":23,"id":14,"outcome":{"status":"success","value":{"type":"batch","data":{"items":[]}}}}"#;
        assert!(matches!(
            decode_response(missing_sequence),
            Err(FrameError::InvalidJson(_))
        ));

        let malformed =
            br#"{"version":23,"id":14,"request":{"batch":{"items":[],"unexpected":true}}}"#;
        let mut framed = malformed.to_vec();
        framed.push(b'\n');
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&framed),
            Err(FrameError::InvalidJson(_))
        ));

        let malformed_item = br#"{"version":23,"id":14,"request":{"batch":{"items":[{"type":"window","target":42,"unexpected":true}]}}}"#;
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
        let window = crate::WindowSnapshot {
            toplevel_identifier: Some("abcdefghijklmnop0000000000000001".to_owned()),
            id: WindowId(u64::MAX),
            parent: Some(WindowId(u64::MAX - 1)),
            kind: crate::WindowKind::Xdg,
            pid: Some(i32::MAX),
            title: Some(escaped.clone()),
            app_id: Some(escaped.clone()),
            class: Some(escaped.clone()),
            instance: Some(escaped.clone()),
            sandbox_engine: Some(escaped.clone()),
            sandbox_app_id: Some(escaped.clone()),
            workspace: crate::WorkspaceLocation::Special(escaped.clone()),
            output: Some(OutputId(escaped.clone())),
            active: true,
            focus_recency: Some(u64::MAX),
            floating: true,
            target_geometry: Some(crate::WindowGeometrySnapshot {
                position: (i32::MIN, i32::MIN),
                size: (i32::MAX, i32::MAX),
            }),
            scrolling: Some(crate::WindowScrollingSnapshot {
                column: usize::MAX,
                row: usize::MAX,
            }),
            group: Some(crate::WindowGroupSnapshot {
                id: u64::MAX,
                index: usize::MAX,
                shown: true,
                locked: true,
            }),
            pinned: true,
            maximized: true,
            minimized: true,
            fullscreen: true,
            windowed_fullscreen: true,
            urgent: true,
            unresponsive: true,
            idle_inhibit: true,
            keep_awake: false,
            icon: Some(crate::WindowIconSnapshot {
                name: Some(escaped.clone()),
                buffers: vec![
                    crate::WindowIconBufferSnapshot {
                        size: i32::MAX,
                        scale: i32::MAX,
                        retained: true
                    };
                    crate::MAX_WINDOW_ICON_BUFFERS
                ],
            }),
        };
        let window_items = (0..(crate::MAX_BATCH_COST / crate::BATCH_WINDOW_COST))
            .map(|_| BatchItemResult {
                query: BatchQueryItem::Window(window.id),
                outcome: BatchItemOutcome::Success(BatchItemData::Window(Box::new(window.clone()))),
            })
            .collect();
        let window_response = Response::success(
            19,
            ResponseData::Batch(BatchResult {
                sequence: u64::MAX,
                items: window_items,
            }),
        );
        let encoded = encode_response(&window_response)
            .expect("maximum-cost escaped sandbox window batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);
        assert_eq!(
            decode_response(&encoded).expect("sandbox metadata must round trip"),
            window_response
        );

        let oversized = Response::success(
            20,
            ResponseData::Windows(vec![window.clone(); crate::MAX_WINDOWS]),
        );
        assert!(matches!(
            encode_response(&oversized),
            Err(FrameError::TooLarge)
        ));
        let mut compact = window;
        compact.title = None;
        compact.app_id = None;
        compact.class = None;
        compact.instance = None;
        compact.sandbox_engine = None;
        compact.sandbox_app_id = None;
        compact.workspace = crate::WorkspaceLocation::Numbered(crate::WorkspaceId(1));
        compact.output = None;
        compact.icon = None;
        let plural =
            Response::success(21, ResponseData::Windows(vec![compact; crate::MAX_WINDOWS]));
        let encoded = encode_response(&plural).expect("maximum compact window list must fit");
        assert_eq!(
            decode_response(&encoded).expect("geometry must round trip"),
            plural
        );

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
            allow_tearing: false,
            tearing_capability: Default::default(),
            gamma_supported: true,
            hdr_supported: true,
            hdr: true,
            sdr_brightness: Some(203),
            scanout_format: Some("ARGB2101010".to_owned()),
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
                sequence: u64::MAX,
                items: output_items,
            }),
        );
        let encoded = encode_response(&output_response)
            .expect("maximum-cost escaped output batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);

        let workspace_items = (0..(crate::MAX_BATCH_COST / crate::BATCH_WORKSPACE_COST))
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
                            name: "x".repeat(32),
                            urgent: false,
                            layout: LayoutKind::Dwindle,
                            master_position: MasterPosition::Bottom,
                            open_as_floating: false,
                            windows: vec![WindowId(u64::MAX); crate::MAX_WINDOWS],
                        },
                    )),
                }
            })
            .collect();
        let workspace_response = Response::success(
            16,
            ResponseData::Batch(BatchResult {
                sequence: u64::MAX,
                items: workspace_items,
            }),
        );
        let encoded = encode_response(&workspace_response)
            .expect("maximum-cost escaped workspace batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);

        let mut input = input_snapshot("event7");
        // server-produced input snapshots can contain at most 64 matched
        // 256-byte Lua selectors and the nineteen fixed input properties
        let escaped_selector = "\u{1}".repeat(256);
        input.name = escaped.clone();
        input.syspath = Some(escaped.clone());
        input.matched_selectors = vec![escaped_selector; 64];
        input.effective = InputSettings {
            enabled: Some(InputEnabled::DisabledOnExternalMouse),
            tap: Some(false),
            tap_drag: Some(false),
            tap_drag_lock: Some(false),
            tap_button_map: Some(TapButtonMap::Lrm),
            natural_scroll: Some(false),
            left_handed: Some(false),
            middle_emulation: Some(false),
            disable_while_typing: Some(false),
            disable_while_trackpointing: Some(false),
            accel_speed: Some(-0.123_456_789_012_345_67),
            accel_profile: Some(AccelProfile::Custom),
            accel_curve: Some(crate::AccelCurve {
                step: f64::MAX,
                points: vec![f64::MAX; 64],
            }),
            scroll_curve: Some(crate::AccelCurve {
                step: f64::MIN_POSITIVE,
                points: vec![f64::MIN_POSITIVE; 64],
            }),
            click_method: Some(ClickMethod::ButtonAreas),
            scroll_method: Some(ScrollMethod::OnButtonDown),
            scroll_button: Some(u32::MAX),
            scroll_button_lock: Some(false),
            scroll_factor: Some(ScrollFactor {
                horizontal: 0.123_456_789_012_345_67,
                vertical: 0.123_456_789_012_345_67,
            }),
        };
        let settings = [
            "enabled",
            "tap",
            "tap_drag",
            "tap_drag_lock",
            "tap_button_map",
            "natural_scroll",
            "left_handed",
            "middle_emulation",
            "disable_while_typing",
            "disable_while_trackpointing",
            "accel_speed",
            "accel_profile",
            "accel_curve",
            "scroll_curve",
            "click_method",
            "scroll_method",
            "scroll_button",
            "scroll_button_lock",
            "scroll_factor",
        ]
        .map(str::to_owned)
        .to_vec();
        input.supported_settings = settings.clone();
        input.unsupported_settings = settings.clone();
        input.warnings = settings
            .into_iter()
            .map(|property| format!("{property}: libinput rejected the validated value"))
            .collect();
        let input_items = (0..(crate::MAX_BATCH_COST / crate::BATCH_INPUT_COST))
            .map(|_| BatchItemResult {
                query: BatchQueryItem::Input(input.id.clone()),
                outcome: BatchItemOutcome::Success(BatchItemData::Input(Box::new(input.clone()))),
            })
            .collect();
        let input_response = Response::success(
            17,
            ResponseData::Batch(BatchResult {
                sequence: u64::MAX,
                items: input_items,
            }),
        );
        let encoded = encode_response(&input_response)
            .expect("maximum-cost escaped input batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);

        let frame = frame_snapshot("DP-2");
        let frame_items = (0..crate::MAX_BATCH_ITEMS)
            .map(|_| BatchItemResult {
                query: BatchQueryItem::Frame(frame.output.clone()),
                outcome: BatchItemOutcome::Success(BatchItemData::Frame(Box::new(frame.clone()))),
            })
            .collect();
        let frame_response = Response::success(
            18,
            ResponseData::Batch(BatchResult {
                sequence: u64::MAX,
                items: frame_items,
            }),
        );
        let encoded = encode_response(&frame_response)
            .expect("maximum-count frame batch must fit its response frame");
        assert!(encoded.len() <= crate::MAX_RESPONSE_BYTES);
    }

    #[test]
    fn pointer_and_plural_workspace_snapshots_fit_the_wire_contract() {
        let request = Request {
            version: PROTOCOL_VERSION,
            id: 39,
            request: RequestKind::Pointer,
        };
        let encoded = encode_request(&request).expect("pointer request encodes");
        let mut decoder = FrameDecoder::new();
        assert_eq!(
            decoder.push(&encoded).expect("pointer request decodes"),
            Some(request)
        );

        let pointer = Response::success(
            39,
            ResponseData::Pointer(PointerSnapshot {
                x: 1600.25,
                y: 360.5,
                output: Some(OutputId("HL-8".to_owned())),
            }),
        );
        let encoded = encode_response(&pointer).expect("pointer response encodes");
        assert_eq!(
            decode_response(&encoded).expect("pointer response decodes"),
            pointer
        );

        let mut workspaces = (1..=crate::MAX_WORKSPACES)
            .map(|number| WorkspaceSnapshot {
                id: WorkspaceId(((number - 1) % 10 + 1) as u8),
                output: Some(OutputId(format!("HL-{number}"))),
                active: number == 1,
                name: format!("{number}"),
                urgent: false,
                layout: LayoutKind::Tile,
                master_position: MasterPosition::Left,
                open_as_floating: false,
                windows: Vec::new(),
            })
            .collect::<Vec<_>>();
        workspaces[0].windows = vec![WindowId(u64::MAX); crate::MAX_WINDOWS];
        let plural = Response::success(40, ResponseData::Workspaces(workspaces));
        let encoded = encode_response(&plural).expect("maximum plural workspace response encodes");
        assert_eq!(
            decode_response(&encoded).expect("plural response decodes"),
            plural
        );

        let escaped_output = "\0".repeat(crate::MAX_STRING_BYTES);
        let Response {
            outcome: Outcome::Success(ResponseData::Workspaces(mut workspaces)),
            ..
        } = plural
        else {
            panic!("plural response must retain workspaces");
        };
        for workspace in &mut workspaces {
            workspace.output = Some(OutputId(escaped_output.clone()));
        }
        let oversized = Response::success(41, ResponseData::Workspaces(workspaces));
        assert!(matches!(
            encode_response(&oversized),
            Err(FrameError::TooLarge)
        ));
    }
    #[test]
    fn maximum_scratchpad_registry_fits_the_escaped_response_budget() {
        let entries = (0..crate::MAX_SCRATCHPADS)
            .map(|index| crate::ScratchpadSnapshot {
                name: format!("{index:0width$}", width = crate::MAX_SCRATCHPAD_NAME_BYTES),
                active: true,
                startup: crate::ScratchpadStartup::WaitingForMap,
                root: Some(crate::WindowId(u64::MAX)),
                // Even a looser per-tool bound fits; the server also bounds the total.
                family: vec![crate::WindowId(u64::MAX); crate::MAX_WINDOWS],
                host: Some(crate::ScratchpadHost {
                    workspace: crate::WorkspaceId(10),
                    output: crate::OutputId("\0".repeat(crate::MAX_STRING_BYTES)),
                }),
                desired_visible: true,
            })
            .collect();
        let response =
            crate::Response::success(u64::MAX, crate::ResponseData::Scratchpads(entries));
        let frame = super::encode_response(&response).expect("bounded registry response");
        assert!(frame.len() <= crate::MAX_RESPONSE_BYTES);
        assert_eq!(
            super::decode_response(&frame).expect("response round trip"),
            response
        );
    }
}
