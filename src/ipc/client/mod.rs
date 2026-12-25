mod binds;
mod geometry;
mod identify;
mod parse;
mod stream;

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use crate::cli;
use sweets_ipc::{
    MAX_RESPONSE_BYTES, Outcome, Request, Response, ResponseData, XWaylandRuntimeState,
    XWaylandSnapshot, decode_response, encode_request,
};

pub(crate) fn run(arguments: Vec<OsString>) -> ExitCode {
    match execute(arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            cli::report(format_args!("sweets msg: {error}"));
            ExitCode::from(error.exit_code())
        }
    }
}

fn execute(arguments: Vec<OsString>) -> Result<(), Error> {
    let command = parse::parse(arguments.into_iter())?;
    if command.help {
        return cli::output(|out| out.write_all(parse::help().as_bytes())).map_err(Error::Output);
    }
    let socket = socket_path()?;
    if command.streaming {
        return match stream::run(
            &socket,
            command.request,
            command.json,
            command.identify_input,
        ) {
            // a stream ends when its reader has gone
            Err(Error::Output(error)) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            result => result,
        };
    }
    let response = transact(&socket, command.request)?;
    let quit_error = match &response.outcome {
        Outcome::Success(ResponseData::QuitWindows(sweets_ipc::QuitWindowsOutcome::TimedOut {
            remaining,
        })) => Some(format!("{remaining} still open")),
        Outcome::Success(ResponseData::QuitWindows(sweets_ipc::QuitWindowsOutcome::Cancelled)) => {
            Some("close-windows quit cancelled".to_owned())
        }
        _ => None,
    };
    if command.json {
        cli::print(serde_json::to_string(&response).map_err(Error::Serialize)?)
            .map_err(Error::Output)?;
        if let Outcome::Error(error) = response.outcome {
            return Err(server_error(error));
        }
    } else if quit_error.is_none() {
        print_human(response)?;
    }
    if let Some(message) = quit_error {
        return Err(Error::Server(message));
    }
    Ok(())
}

fn transact(path: &PathBuf, request: Request) -> Result<Response, Error> {
    let mut stream = connect(path)?;
    let expected_id = request.id;
    let encoded = encode_request(&request).map_err(Error::Frame)?;
    stream.write_all(&encoded).map_err(Error::Io)?;
    let wait_seconds = match request.request {
        sweets_ipc::RequestKind::PickWindow => Some(sweets_ipc::PICK_WINDOW_TIMEOUT_SECS),
        sweets_ipc::RequestKind::QuitCloseWindows => {
            Some(u64::from(sweets_config::QUIT_TIMEOUT_MAX_SECS))
        }
        _ => None,
    };
    if let Some(wait) = wait_seconds {
        stream
            .set_read_timeout(Some(Duration::from_secs(wait + 2)))
            .map_err(Error::Io)?;
    }

    // A newline ends the request; half-closing can race the server's close on FreeBSD.
    let mut response = Vec::with_capacity(4096);
    stream
        .take((MAX_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut response)
        .map_err(Error::Io)?;
    if response.len() > MAX_RESPONSE_BYTES {
        return Err(Error::Protocol(
            "response exceeds the size limit".to_owned(),
        ));
    }
    let response = decode_response(&response).map_err(Error::Frame)?;
    validate_response(&response, expected_id)?;
    Ok(response)
}

fn connect(path: &PathBuf) -> Result<UnixStream, Error> {
    let stream = UnixStream::connect(path).map_err(|source| Error::Connect {
        path: path.clone(),
        source,
    })?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(Error::Io)?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(Error::Io)?;
    Ok(stream)
}

fn validate_response(response: &Response, expected_id: u64) -> Result<(), Error> {
    if response.version != sweets_ipc::PROTOCOL_VERSION {
        return Err(Error::Protocol(format!(
            "the running compositor speaks IPC protocol {}, but this `sweets msg` speaks {}; \
             log out and back in to run the updated Sweets",
            response.version,
            sweets_ipc::PROTOCOL_VERSION
        )));
    }
    // the server answers a request it could not decode with ID 0
    let undecoded = response.id == 0 && matches!(response.outcome, Outcome::Error(_));
    if response.id != expected_id && !undecoded {
        return Err(Error::Protocol(
            "response request identifier does not match".to_owned(),
        ));
    }
    Ok(())
}

fn print_human(response: Response) -> Result<(), Error> {
    let value = match response.outcome {
        Outcome::Success(value) => value,
        Outcome::Error(error) => return Err(server_error(error)),
    };
    match value {
        ResponseData::SystemInfo(info) => cli::output(|out| crate::system_info::write(out, &info)),
        ResponseData::Pointer(snapshot) => cli::print(format_args!(
            "x: {}\ny: {}\noutput: {}",
            snapshot.x,
            snapshot.y,
            snapshot.output.as_ref().map_or("none", |output| &output.0)
        )),
        ResponseData::PickedWindow(result) => match result {
            sweets_ipc::PickedWindow::Selected(window) => cli::print(window.0),
            sweets_ipc::PickedWindow::Cancelled => cli::print("cancelled"),
            sweets_ipc::PickedWindow::TimedOut => cli::print("timed out"),
        },
        ResponseData::QuitWindows(sweets_ipc::QuitWindowsOutcome::Quitting) => {
            cli::print("quitting")
        }
        ResponseData::Xwayland(snapshot) => cli::output(|out| write_xwayland(out, &snapshot)),
        ResponseData::WindowIcon(snapshot) => cli::print(snapshot.data),
        ResponseData::Binds(snapshot) => cli::output(|out| binds::write_binds(out, &snapshot)),
        value => cli::print(serde_json::to_string_pretty(&value).map_err(Error::Serialize)?),
    }
    .map_err(Error::Output)
}

fn write_xwayland(out: &mut dyn Write, snapshot: &XWaylandSnapshot) -> io::Result<()> {
    writeln!(out, "state: {}", xwayland_state(snapshot.lifecycle))?;
    writeln!(
        out,
        "configured: {}",
        enablement_label(snapshot.configured_enabled)
    )?;
    writeln!(
        out,
        "effective: {}",
        enablement_label(snapshot.effective_enabled)
    )?;
    writeln!(
        out,
        "display: {}",
        snapshot.display.as_deref().unwrap_or("none")
    )?;
    writeln!(out, "generation: {}", snapshot.generation)?;
    writeln!(
        out,
        "failures: {}/{} consecutive",
        snapshot.consecutive_failures, snapshot.failure_limit
    )?;
    match snapshot.retry_delay_ms {
        Some(delay) => writeln!(out, "retry: {delay} ms")?,
        None if snapshot.lifecycle == XWaylandRuntimeState::Unavailable => {
            writeln!(out, "retry: exhausted")?;
        }
        None => writeln!(out, "retry: none")?,
    }
    writeln!(out, "stable reset: {} ms", snapshot.stable_reset_ms)?;
    writeln!(
        out,
        "windows: {} managed, {} pending, {} unmanaged",
        snapshot.managed_windows, snapshot.pending_windows, snapshot.unmanaged_windows
    )?;
    writeln!(
        out,
        "restart required: {}",
        yes_no(snapshot.restart_required)
    )?;
    writeln!(out, "stale display: {}", yes_no(snapshot.stale_display))?;
    if snapshot.stale_display {
        writeln!(
            out,
            "warning: existing processes may retain the previous DISPLAY; future launches use the current value"
        )?;
    }
    Ok(())
}

fn xwayland_state(state: XWaylandRuntimeState) -> &'static str {
    match state {
        XWaylandRuntimeState::Disabled => "disabled",
        XWaylandRuntimeState::Starting => "starting",
        XWaylandRuntimeState::ReadyToStartXwm => "ready-to-start-xwm",
        XWaylandRuntimeState::Ready => "ready",
        XWaylandRuntimeState::Backoff => "backoff",
        XWaylandRuntimeState::Unavailable => "unavailable",
        XWaylandRuntimeState::Stopping => "stopping",
    }
}

fn enablement_label(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn server_error(error: sweets_ipc::IpcError) -> Error {
    Error::Server(format!("{}: {}", error.code.as_str(), error.message))
}

fn socket_path() -> Result<PathBuf, Error> {
    if let Some(path) = env::var_os("SWEETS_SOCKET") {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            return Ok(path);
        }
        return Err(Error::Discovery(
            "SWEETS_SOCKET must contain an absolute path".to_owned(),
        ));
    }
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            Error::Discovery(
                "SWEETS_SOCKET is unset and XDG_RUNTIME_DIR is not absolute".to_owned(),
            )
        })?;
    let display = env::var_os("WAYLAND_DISPLAY").ok_or_else(|| {
        Error::Discovery("SWEETS_SOCKET and WAYLAND_DISPLAY are unset".to_owned())
    })?;
    if display.is_empty()
        || display == OsStr::new(".")
        || display == OsStr::new("..")
        || PathBuf::from(&display).components().count() != 1
    {
        return Err(Error::Discovery(
            "WAYLAND_DISPLAY cannot identify a Sweets socket".to_owned(),
        ));
    }
    Ok(runtime.join(format!("sweets-{}.sock", display.to_string_lossy())))
}

#[derive(Debug)]
enum Error {
    Usage(String),
    Discovery(String),
    Connect { path: PathBuf, source: io::Error },
    Io(io::Error),
    Output(io::Error),
    Frame(sweets_ipc::FrameError),
    Serialize(serde_json::Error),
    Protocol(String),
    Server(String),
}

impl Error {
    fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Discovery(_) | Self::Connect { .. } => 3,
            Self::Io(_)
            | Self::Output(_)
            | Self::Frame(_)
            | Self::Serialize(_)
            | Self::Protocol(_)
            | Self::Server(_) => 4,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message)
            | Self::Discovery(message)
            | Self::Protocol(message)
            | Self::Server(message) => write!(formatter, "{message}"),
            Self::Connect { path, source } => {
                write!(formatter, "cannot connect to {}: {source}", path.display())
            }
            Self::Io(error) => write!(formatter, "socket I/O failed: {error}"),
            Self::Output(error) => write!(formatter, "cannot write output: {error}"),
            Self::Frame(error) => error.fmt(formatter),
            Self::Serialize(error) => write!(formatter, "cannot format response: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use sweets_ipc::{ErrorCode, IpcError, PROTOCOL_VERSION, Response, ResponseData};

    use super::validate_response;

    #[test]
    fn mismatched_replies_name_both_versions_and_keep_undecoded_errors() {
        let refusal = |id| Response::error(id, IpcError::new(ErrorCode::InvalidFrame, "unknown"));
        let mut older = refusal(0);
        older.version = PROTOCOL_VERSION - 1;
        let message = validate_response(&older, 1)
            .expect_err("another protocol")
            .to_string();
        assert!(message.contains(&format!("protocol {}", PROTOCOL_VERSION - 1)));
        assert!(message.contains(&format!("speaks {PROTOCOL_VERSION};")));

        assert!(validate_response(&refusal(0), 1).is_ok());
        assert!(validate_response(&refusal(2), 1).is_err());
        let stray = Response::success(0, ResponseData::Outputs(Vec::new()));
        assert!(validate_response(&stray, 1).is_err());
    }
}
