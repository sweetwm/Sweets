mod parse;
mod stream;

use std::{
    env,
    ffi::OsStr,
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use sweets_ipc::{MAX_RESPONSE_BYTES, Outcome, Request, Response, decode_response, encode_request};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sweetctl: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn run() -> Result<(), Error> {
    let command = parse::parse(env::args_os().skip(1))?;
    if command.help {
        print!("{}", parse::help());
        return Ok(());
    }
    let socket = socket_path()?;
    if command.streaming {
        return stream::subscribe(&socket, command.request, command.json);
    }
    let response = transact(&socket, command.request)?;
    if command.json {
        println!(
            "{}",
            serde_json::to_string(&response).map_err(Error::Serialize)?
        );
        if let Outcome::Error(error) = response.outcome {
            return Err(server_error(error));
        }
    } else {
        print_human(response)?;
    }
    Ok(())
}

fn transact(path: &PathBuf, request: Request) -> Result<Response, Error> {
    let mut stream = connect(path)?;
    let expected_id = request.id;
    let encoded = encode_request(&request).map_err(Error::Frame)?;
    stream.write_all(&encoded).map_err(Error::Io)?;
    stream.shutdown(Shutdown::Write).map_err(Error::Io)?;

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
    if response.version != sweets_ipc::PROTOCOL_VERSION || response.id != expected_id {
        return Err(Error::Protocol(
            "response version or request identifier does not match".to_owned(),
        ));
    }
    Ok(())
}

fn print_human(response: Response) -> Result<(), Error> {
    match response.outcome {
        Outcome::Success(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).map_err(Error::Serialize)?
            );
            Ok(())
        }
        Outcome::Error(error) => Err(server_error(error)),
    }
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
            Self::Frame(error) => error.fmt(formatter),
            Self::Serialize(error) => write!(formatter, "cannot format response: {error}"),
        }
    }
}
