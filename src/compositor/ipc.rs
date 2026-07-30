mod actions;
mod snapshots;

use std::io;

use calloop::{LoopHandle, PostAction};
use sweets_ipc::{
    BackendSnapshot, ErrorCode, IpcError, LockSnapshot, PROTOCOL_VERSION, Request, RequestKind,
    Response, ResponseData, StatusSnapshot,
};
use tracing::debug;

use crate::ipc::{ConnectionRead, IpcConnection};

use self::snapshots::capabilities;
use super::RuntimeState;

impl RuntimeState {
    pub(crate) fn handle_ipc_connection(
        &mut self,
        connection: &IpcConnection,
        handle: &LoopHandle<'static, RuntimeState>,
    ) -> io::Result<PostAction> {
        let response = match connection.read_request() {
            ConnectionRead::Pending => return Ok(PostAction::Continue),
            ConnectionRead::Request(request) => self.ipc_response(request),
            ConnectionRead::Invalid(message) => {
                Response::error(0, IpcError::new(ErrorCode::InvalidFrame, message))
            }
            ConnectionRead::InvalidOwned(message) => {
                Response::error(0, IpcError::new(ErrorCode::InvalidFrame, bounded(&message)))
            }
        };
        if let Some(token) = connection.take_deadline() {
            handle.remove(token);
        }
        self.ipc.close_client(connection.id());
        if let Err(error) = connection.send_response(&response) {
            debug!(client_id = connection.id(), %error, "closed unreadable IPC client");
        }
        Ok(PostAction::Remove)
    }

    fn ipc_response(&mut self, request: Request) -> Response {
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
            RequestKind::Version => Ok(ResponseData::Version(capabilities())),
            RequestKind::Outputs => self.ipc_outputs().map(ResponseData::Outputs),
            RequestKind::Workspaces => self.ipc_workspaces().map(ResponseData::Workspaces),
            RequestKind::Views => self.ipc_views().map(ResponseData::Views),
            RequestKind::Inputs => self.ipc_inputs().map(ResponseData::Inputs),
            RequestKind::Config => Ok(ResponseData::Config(self.active_config.ipc_snapshot())),
            RequestKind::Status => Ok(ResponseData::Status(StatusSnapshot {
                locked: LockSnapshot {
                    active: self.compositor.is_session_locked(),
                },
                backend: BackendSnapshot {
                    kind: self.backend.name().to_owned(),
                    rendering_active: self.backend.rendering_active(),
                    runtime_output_override: self.backend.has_runtime_monitor_override(),
                },
            })),
            RequestKind::Action(action) => self.ipc_action(action).map(ResponseData::Action),
        };
        match result {
            Ok(value) => Response::success(request.id, value),
            Err(error) => Response::error(request.id, error),
        }
    }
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

fn bounded(value: &str) -> String {
    let mut end = value.len().min(sweets_ipc::MAX_STRING_BYTES);
    while !value.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    value[..end].to_owned()
}
