mod actions;
mod activity;
mod binding_mode;
mod binds;
mod events;
mod geometry;
mod keyboard;
mod output_power;
mod scratchpad;
mod snapshots;
mod system_info;

use std::{collections::HashSet, io};

use calloop::{LoopHandle, PostAction, Readiness};
use sweets_ipc::{
    ErrorCode, EventFilter, IpcError, LockSnapshot, PROTOCOL_VERSION, Request, RequestKind,
    Response, ResponseData, StatusSnapshot, Subscription, SubscriptionAck,
};
use tracing::debug;

use crate::ipc::{ConnectionRead, IpcConnection};

use self::snapshots::capabilities;
use super::State;

fn ipc_workspace_location(
    workspace: crate::desktop::WorkspaceRef,
    special_name: Option<&sweets_config::SpecialName>,
    scratchpad_name: Option<&sweets_config::ScratchpadName>,
) -> sweets_ipc::WorkspaceLocation {
    if let Some(name) = scratchpad_name {
        return sweets_ipc::WorkspaceLocation::Scratchpad(name.to_string());
    }
    match workspace.numbered() {
        Some(workspace) => {
            sweets_ipc::WorkspaceLocation::Numbered(sweets_ipc::WorkspaceId(workspace.number()))
        }
        // a view whose workspace is special always resolves a name; the default
        // stands in only if a record were pruned under a live view
        None => sweets_ipc::WorkspaceLocation::Special(special_name.map_or_else(
            || sweets_config::SpecialName::default().to_string(),
            sweets_config::SpecialName::to_string,
        )),
    }
}

impl State {
    pub(crate) fn handle_ipc_connection(
        &mut self,
        readiness: Readiness,
        connection: &IpcConnection,
        handle: &LoopHandle<'static, State>,
    ) -> io::Result<PostAction> {
        if connection.is_interactive() {
            if readiness.error
                || (readiness.readable
                    && !matches!(connection.read_request(), ConnectionRead::Pending))
            {
                return Ok(self.remove_ipc_connection(connection, handle));
            }
            return Ok(PostAction::Continue);
        }
        if connection.is_subscribed() {
            if readiness.error
                || (readiness.writable && connection.flush_output().is_err())
                || (readiness.readable
                    && !matches!(connection.read_request(), ConnectionRead::Pending))
            {
                return Ok(self.remove_ipc_connection(connection, handle));
            }
            return Ok(PostAction::Continue);
        }
        if readiness.error {
            return Ok(self.remove_ipc_connection(connection, handle));
        }
        if connection.has_pending_response() {
            let flushed = connection.flush_output();
            return Ok(self.finish_reply(connection, flushed, handle));
        }
        let response = match connection.read_request() {
            ConnectionRead::Pending => return Ok(PostAction::Continue),
            ConnectionRead::Request(request) => {
                if request.version == PROTOCOL_VERSION {
                    match &request.request {
                        kind @ (RequestKind::PickWindow | RequestKind::QuitCloseWindows) => {
                            let admitted = if matches!(kind, RequestKind::PickWindow) {
                                self.begin_ipc_pick(
                                    connection.id(),
                                    request.id,
                                    self.backend.rendering_active(),
                                    handle,
                                )
                            } else {
                                self.begin_quit_close_windows(Some((connection.id(), request.id)))
                            };
                            match admitted {
                                Ok(()) => {
                                    Self::cancel_ipc_idle_deadline(connection, handle);
                                    connection.begin_interactive();
                                    return Ok(PostAction::Continue);
                                }
                                Err(error) => {
                                    debug!(?error, ?kind, "refused deferred IPC request");
                                    let response = Response::error(request.id, error);
                                    return Ok(self.reply_once(connection, &response, handle));
                                }
                            }
                        }
                        RequestKind::Subscribe(subscription) => {
                            return self.subscribe(
                                connection,
                                request.id,
                                subscription.clone(),
                                handle,
                            );
                        }
                        RequestKind::ResumeEvents(query) => {
                            return self.resume_events(
                                connection,
                                request.id,
                                query.clone(),
                                handle,
                            );
                        }
                        _ => {}
                    }
                }
                self.ipc_response(request, handle)
            }
            ConnectionRead::Closed => {
                return Ok(self.remove_ipc_connection(connection, handle));
            }
            ConnectionRead::Invalid(message) => {
                Response::error(0, IpcError::new(ErrorCode::InvalidFrame, message))
            }
            ConnectionRead::InvalidOwned(message) => {
                Response::error(0, IpcError::new(ErrorCode::InvalidFrame, bounded(&message)))
            }
        };
        Ok(self.reply_once(connection, &response, handle))
    }

    fn subscribe(
        &mut self,
        connection: &IpcConnection,
        request_id: u64,
        subscription: Subscription,
        handle: &LoopHandle<'static, State>,
    ) -> io::Result<PostAction> {
        let filters = validated_filters(subscription).and_then(|filters| {
            if !self.ipc.has_subscribers() {
                let observed = self.ipc_observed_state()?;
                self.ipc.seed_events(observed);
            }
            Ok(filters)
        });
        let response = match filters {
            Ok(filters) => {
                let response = Response::success(
                    request_id,
                    ResponseData::Subscribed(SubscriptionAck {
                        filters: filters.clone(),
                        sequence: self.ipc.sequence(),
                    }),
                );
                return self.establish_event_stream(connection, filters, response, false, handle);
            }
            Err(error) => Response::error(request_id, error),
        };
        Ok(self.reply_once(connection, &response, handle))
    }

    fn resume_events(
        &mut self,
        connection: &IpcConnection,
        request_id: u64,
        query: sweets_ipc::EventReplayQuery,
        handle: &LoopHandle<'static, State>,
    ) -> io::Result<PostAction> {
        let resumed = self.ipc_resume_events(query, handle).and_then(|resumed| {
            if !self.ipc.has_subscribers() {
                let observed = self.ipc_observed_state()?;
                self.ipc.seed_events(observed);
            }
            Ok(resumed)
        });
        let response = match resumed {
            Ok(resumed) => {
                let filters = resumed.filters.clone();
                let response = Response::success(request_id, ResponseData::Resumed(resumed));
                return self.establish_event_stream(connection, filters, response, true, handle);
            }
            Err(error) => Response::error(request_id, error),
        };
        Ok(self.reply_once(connection, &response, handle))
    }

    fn establish_event_stream(
        &mut self,
        connection: &IpcConnection,
        filters: Vec<EventFilter>,
        mut response: Response,
        resumed: bool,
        handle: &LoopHandle<'static, State>,
    ) -> io::Result<PostAction> {
        let activity = filters.contains(&EventFilter::InputActivity);
        connection.subscribe(filters);
        let unlocked = !self.is_session_locked();
        self.ipc
            .mark_subscribed(connection.id(), activity, unlocked);
        match &mut response.outcome {
            sweets_ipc::Outcome::Success(ResponseData::Subscribed(ack)) => {
                ack.sequence = self.ipc.sequence();
            }
            sweets_ipc::Outcome::Success(ResponseData::Resumed(ack)) => {
                ack.sequence = self.ipc.sequence();
            }
            _ => {}
        }
        if let Err(error) = connection.send_response(&response) {
            debug!(client_id = connection.id(), %error, resumed, "closed unreadable IPC subscriber");
            return Ok(self.remove_ipc_connection(connection, handle));
        }
        // a longer acknowledgment keeps the deadline until `refresh_interests` sees it sent
        if !connection.has_pending_response() {
            Self::cancel_ipc_idle_deadline(connection, handle);
        }
        debug!(
            client_id = connection.id(),
            resumed, "registered IPC subscriber"
        );
        Ok(PostAction::Continue)
    }

    fn reply_once(
        &mut self,
        connection: &IpcConnection,
        response: &Response,
        handle: &LoopHandle<'static, State>,
    ) -> PostAction {
        let sent = connection.send_response(response);
        if sent.is_ok() && connection.has_pending_response() {
            debug!(
                client_id = connection.id(),
                "queued the rest of an IPC reply"
            );
            self.ipc.queue_reply(connection.id());
        }
        self.finish_reply(connection, sent, handle)
    }

    fn finish_reply(
        &mut self,
        connection: &IpcConnection,
        sent: io::Result<()>,
        handle: &LoopHandle<'static, State>,
    ) -> PostAction {
        match sent {
            Ok(()) if connection.has_pending_response() => return PostAction::Continue,
            Ok(()) => {}
            Err(error) => {
                debug!(client_id = connection.id(), %error, "closed unreadable IPC client");
            }
        }
        self.remove_ipc_connection(connection, handle)
    }

    fn remove_ipc_connection(
        &mut self,
        connection: &IpcConnection,
        handle: &LoopHandle<'static, State>,
    ) -> PostAction {
        Self::cancel_ipc_idle_deadline(connection, handle);
        self.ipc.close_client(connection.id());
        PostAction::Remove
    }

    fn cancel_ipc_idle_deadline(connection: &IpcConnection, handle: &LoopHandle<'static, State>) {
        if let Some(token) = connection.take_deadline() {
            handle.remove(token);
        }
    }

    fn ipc_response(&mut self, request: Request, handle: &LoopHandle<'static, State>) -> Response {
        if request.version != PROTOCOL_VERSION {
            return Response::error(
                request.id,
                IpcError::new(
                    ErrorCode::UnsupportedVersion,
                    format!(
                        "unsupported IPC version {}; expected {PROTOCOL_VERSION}",
                        request.version
                    ),
                ),
            );
        }
        let result = match request.request {
            RequestKind::PickWindow | RequestKind::QuitCloseWindows => Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "deferred request could not be established",
            )),
            RequestKind::Version => Ok(ResponseData::Version(capabilities())),
            RequestKind::SystemInfo => {
                Ok(ResponseData::SystemInfo(Box::new(self.ipc_system_info())))
            }
            RequestKind::Outputs => self.ipc_outputs().map(ResponseData::Outputs),
            RequestKind::Output(output) => self.ipc_output(output).map(ResponseData::Output),
            RequestKind::Workspaces => self.ipc_workspaces().map(ResponseData::Workspaces),
            RequestKind::Workspace(workspace) => {
                self.ipc_workspace(workspace).map(ResponseData::Workspace)
            }
            RequestKind::Pointer => self.ipc_pointer().map(ResponseData::Pointer),
            RequestKind::Keyboard => self.ipc_keyboard().map(ResponseData::Keyboard),
            RequestKind::Batch(batch) => self.ipc_batch(batch, handle).map(ResponseData::Batch),
            RequestKind::ReplayEvents(replay) => self
                .ipc_replay_events(replay, handle)
                .map(ResponseData::ReplayedEvents),
            RequestKind::ResumeEvents(_) => Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "event resume request could not be established",
            )),
            RequestKind::SpecialWorkspace => self
                .ipc_special_workspaces()
                .map(ResponseData::SpecialWorkspace),
            RequestKind::Scratchpads => self.ipc_scratchpads().map(ResponseData::Scratchpads),
            RequestKind::Scratchpad(name) => {
                self.ipc_scratchpad(&name).map(ResponseData::Scratchpad)
            }
            RequestKind::Windows => self.ipc_windows().map(ResponseData::Windows),
            RequestKind::Layers => self.ipc_layers().map(ResponseData::Layers),
            RequestKind::Captures => self.ipc_captures().map(ResponseData::Captures),
            RequestKind::Window(window) => self
                .ipc_window(window)
                .map(Box::new)
                .map(ResponseData::Window),
            RequestKind::WindowRule(window) => self
                .ipc_window_rule(window)
                .map(Box::new)
                .map(ResponseData::WindowRule),
            RequestKind::WindowIcon(query) => {
                self.ipc_window_icon(query).map(ResponseData::WindowIcon)
            }
            RequestKind::WindowAppearance(window) => self
                .ipc_window_appearance(window)
                .map(Box::new)
                .map(ResponseData::WindowAppearance),
            RequestKind::InputActivity => {
                self.update_input_activity(handle);
                Ok(ResponseData::InputActivity(self.ipc.activity.snapshot()))
            }
            RequestKind::Inputs => self.ipc_inputs().map(ResponseData::Inputs),
            RequestKind::Input(input) => self
                .ipc_input(input)
                .map(|input| ResponseData::Input(Box::new(input))),
            RequestKind::Frames => Ok(ResponseData::Frames(
                self.frame_clock_snapshots(crate::frame::monotonic_now()),
            )),
            RequestKind::Frame(output) => self
                .ipc_frame(output)
                .map(|frame| ResponseData::Frame(Box::new(frame))),
            RequestKind::Config => Ok(ResponseData::Config(
                self.active_config
                    .ipc_snapshot(self.config_watcher.ipc_snapshot()),
            )),
            RequestKind::ConfigSettings => Ok(ResponseData::ConfigSettings(
                self.active_config.ipc_settings(),
            )),
            RequestKind::Status => {
                let runtime = self.ipc_runtime_status();
                Ok(ResponseData::Status(StatusSnapshot {
                    overview: runtime.overview,
                    gaming_mode: runtime.gaming_mode,
                    selected_output: runtime.selected_output,
                    shortcuts_inhibited: runtime.shortcuts_inhibited,
                    locked: LockSnapshot {
                        active: self.is_session_locked(),
                    },
                    backend: self.ipc_backend(),
                    binding_mode: runtime.binding_mode,
                    explicit_sync: self.ipc_explicit_sync(),
                }))
            }
            RequestKind::Xwayland => Ok(ResponseData::Xwayland(self.xwayland.snapshot(
                self.active_config.current().xwayland().enabled(),
                self.x11_window_counts(),
            ))),
            RequestKind::Binds(query) => self.ipc_binds(query).map(ResponseData::Binds),
            RequestKind::Subscribe(_) => Err(IpcError::new(
                ErrorCode::InvalidRequest,
                "subscription request could not be established",
            )),
            RequestKind::Action(action) => self.ipc_action(action).map(ResponseData::Action),
        };
        match result {
            Ok(value) => Response::success(request.id, value),
            Err(error) => Response::error(request.id, error),
        }
    }
}

fn validate_output_id(output: &str) -> Result<(), IpcError> {
    if output.is_empty() || output.len() > sweets_ipc::MAX_STRING_BYTES {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "output ID is empty or exceeds the string limit",
        ));
    }
    Ok(())
}

fn validate_input_id(input: &str) -> Result<(), IpcError> {
    if input.is_empty() || input.len() > sweets_ipc::MAX_STRING_BYTES {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "input ID is empty or exceeds the string limit",
        ));
    }
    Ok(())
}

fn validated_filters(subscription: Subscription) -> Result<Vec<EventFilter>, IpcError> {
    validate_event_filters(&subscription.filters, "subscription")?;
    Ok(subscription.filters)
}

fn validate_event_filters(filters: &[EventFilter], context: &str) -> Result<(), IpcError> {
    if filters.is_empty() {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            format!("{context} must contain at least one event filter"),
        ));
    }
    if filters.len() > EventFilter::ALL.len() {
        return Err(IpcError::new(
            ErrorCode::LimitExceeded,
            format!("{context} contains too many event filters"),
        ));
    }
    let unique = filters.iter().copied().collect::<HashSet<_>>();
    if unique.len() != filters.len() {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            format!("{context} event filters must be unique"),
        ));
    }
    Ok(())
}

fn bounded_count(count: usize, limit: usize, kind: &str) -> Result<(), IpcError> {
    if count > limit {
        return Err(IpcError::new(
            ErrorCode::LimitExceeded,
            format!("{kind} snapshot exceeds its collection limit"),
        ));
    }
    Ok(())
}

pub(super) fn bounded(value: &str) -> String {
    clipped(value, sweets_ipc::MAX_STRING_BYTES)
}

fn clipped(value: &str, limit: usize) -> String {
    clip(value, limit).to_owned()
}

/// the longest prefix of value within limit bytes that ends on a character
fn clip(value: &str, limit: usize) -> &str {
    let mut end = value.len().min(limit);
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    &value[..end]
}

#[cfg(test)]
mod tests {
    use super::{validate_event_filters, validate_input_id, validate_output_id};
    use sweets_ipc::{ErrorCode, EventFilter};

    #[test]
    fn targeted_string_ids_reject_empty_and_oversized_values() {
        for validate in [
            validate_input_id as fn(&str) -> Result<(), sweets_ipc::IpcError>,
            validate_output_id,
        ] {
            assert_eq!(
                validate("").expect_err("empty ID must fail").code,
                ErrorCode::InvalidRequest
            );
            assert_eq!(
                validate(&"x".repeat(sweets_ipc::MAX_STRING_BYTES + 1))
                    .expect_err("oversized ID must fail")
                    .code,
                ErrorCode::InvalidRequest
            );
            assert!(validate("event7").is_ok());
        }
    }

    #[test]
    fn event_filters_are_nonempty_unique_and_bounded() {
        assert_eq!(
            validate_event_filters(&[], "event replay")
                .expect_err("empty filters must fail")
                .code,
            ErrorCode::InvalidRequest
        );
        assert_eq!(
            validate_event_filters(
                &[EventFilter::Workspace, EventFilter::Workspace],
                "event replay",
            )
            .expect_err("duplicate filters must fail")
            .code,
            ErrorCode::InvalidRequest
        );
        assert!(validate_event_filters(&EventFilter::ALL, "event replay").is_ok());
    }
}
