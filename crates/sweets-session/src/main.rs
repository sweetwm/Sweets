use std::{
    env,
    ffi::{OsStr, OsString},
    io::IsTerminal,
    os::unix::process::CommandExt,
    process::{Command, ExitCode, Stdio},
};

use rustix::fs::Mode;
use sweets_session::STALE_SESSION_NAMES;

mod environment;
mod log_archive;
mod timestamp;
mod xwayland;

use log_archive::SessionLog;

const SESSION_ENVIRONMENT: [(&str, &str); 6] = [
    ("XDG_CURRENT_DESKTOP", "Sweets"),
    ("XDG_SESSION_DESKTOP", "sweets"),
    ("DESKTOP_SESSION", "sweets"),
    ("XDG_SESSION_TYPE", "wayland"),
    ("SWEETS_BACKEND", "native"),
    ("SWEETS_SESSION", "1"),
];

fn main() -> ExitCode {
    rustix::process::umask(Mode::from(0o077));

    match launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sweets-session: {}", error.message);
            ExitCode::from(error.code)
        }
    }
}

fn launch() -> Result<(), LaunchError> {
    let invocation = Invocation::parse()?;
    let mut session_log = SessionLog::open().map_err(LaunchError::failure)?;

    session_log.log(&format!(
        "starting sweets-session pid={}",
        std::process::id()
    ));
    log_environment_summary(&mut session_log);
    session_log.log(&format!("debug_log={}", u8::from(invocation.debug_log)));

    if let Err(message) = environment::validate_runtime_dir() {
        session_log.error(&message);
        return Err(LaunchError::failure(message));
    }
    xwayland::probe(&mut session_log);

    let sweets = match environment::find_sweets() {
        Ok(path) => path,
        Err(message) => {
            session_log.error(&message);
            return Err(LaunchError::failure(message));
        }
    };
    session_log.log(&format!("exec {} backend=native", sweets.display()));

    let redirect_output = invocation.debug_log || !std::io::stderr().is_terminal();
    if invocation.debug_log {
        session_log.log(&format!(
            "debug-log mode enabled; appending compositor diagnostics to {}",
            session_log.path().display()
        ));
        session_log.log(&format!(
            "debug-log filter RUST_LOG={}",
            env::var("RUST_LOG").unwrap_or_else(|_| DEBUG_LOG_FILTER.to_owned())
        ));
    } else if redirect_output {
        session_log.log(&format!(
            "stderr is not a terminal; appending compositor diagnostics to {}",
            session_log.path().display()
        ));
    }

    let mut command = Command::new(&sweets);
    command.args(invocation.compositor_arguments);
    configure_session_environment(&mut command);
    if invocation.debug_log {
        configure_debug_log_environment(&mut command);
    }
    if redirect_output {
        redirect_to_log(&mut command, &session_log)?;
    }

    let error = command.exec();
    let message = format!("cannot execute {}: {error}", sweets.display());
    session_log.error(&message);
    Err(LaunchError::failure(message))
}

fn configure_session_environment(command: &mut Command) {
    for name in STALE_SESSION_NAMES.iter().copied() {
        command.env_remove(name);
    }
    for (name, value) in SESSION_ENVIRONMENT {
        command.env(name, value);
    }
}

/// The filter a debug-log session runs with when the user set none.
///
/// The compositor's logging reads `RUST_LOG` and nothing else, so `--debug-log`
/// only ever redirected stderr into the session log: the log was durable and
/// empty of everything worth reading. A session started deliberately to
/// diagnose something was therefore indistinguishable from a normal one, and a
/// reproduction captured in it answered nothing.
///
/// Both `shell` and `rendering` are included, and the second was learned the
/// hard way: a diagnostic added to the renderer was invisible for a whole round
/// of investigation because the filter stopped at `shell`, and its absence from
/// the log read as the code path never being taken. Neither module logs per
/// frame; their debug lines are bounded by transitions.
///
/// An explicit `RUST_LOG` still wins, so this only fills a gap.
const DEBUG_LOG_FILTER: &str = "sweets=info,sweets::shell=debug,sweets::rendering=debug";

fn configure_debug_log_environment(command: &mut Command) {
    if env::var_os("RUST_LOG").is_none() {
        command.env("RUST_LOG", DEBUG_LOG_FILTER);
    }
    // The settled-presentation audit is blind while a transition owns the
    // desktop, which is exactly where a window gets drawn at a geometry its
    // committed content does not cover - chrome and backdrop present, client
    // pixels missing. No capture is fast enough to photograph that, so the
    // compositor compares the two sizes on the frame itself. It is off in an
    // ordinary session because it is per drawn view per frame; a session
    // started deliberately to diagnose something is not an ordinary session,
    // and it reports each distinct mismatch once rather than per frame.
    if env::var_os("SWEETS_DEBUG_PRESENTATION_COVERAGE").is_none() {
        command.env("SWEETS_DEBUG_PRESENTATION_COVERAGE", "1");
    }
}

fn redirect_to_log(command: &mut Command, session_log: &SessionLog) -> Result<(), LaunchError> {
    let stdout = session_log
        .try_clone()
        .map_err(|error| LaunchError::failure(format!("cannot clone session log: {error}")))?;
    let stderr = session_log
        .try_clone()
        .map_err(|error| LaunchError::failure(format!("cannot clone session log: {error}")))?;
    command
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    Ok(())
}

fn log_environment_summary(session_log: &mut SessionLog) {
    log_environment(session_log, &["USER", "HOME", "PATH"]);
    log_environment(session_log, &["XDG_RUNTIME_DIR", "XDG_STATE_HOME"]);
    log_environment(session_log, &["WAYLAND_DISPLAY", "DISPLAY"]);
}

fn log_environment(session_log: &mut SessionLog, names: &[&str]) {
    let values = names
        .iter()
        .map(|name| {
            let value = env::var_os(name)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| OsString::from("<unset>"));
            format!("{name}={}", value.to_string_lossy())
        })
        .collect::<Vec<_>>()
        .join(" ");
    session_log.log(&format!("env {values}"));
}

struct Invocation {
    debug_log: bool,
    compositor_arguments: Vec<OsString>,
}

impl Invocation {
    fn parse() -> Result<Self, LaunchError> {
        let debug_log = parse_debug_log(env::var_os("SWEETS_SESSION_DEBUG_LOG"))?;
        let mut compositor_arguments = env::args_os().skip(1).collect::<Vec<_>>();
        let debug_flag = compositor_arguments
            .first()
            .is_some_and(|argument| argument == OsStr::new("--debug-log"));
        if debug_flag {
            compositor_arguments.remove(0);
        }
        Ok(Self {
            debug_log: debug_log || debug_flag,
            compositor_arguments,
        })
    }
}

fn parse_debug_log(value: Option<OsString>) -> Result<bool, LaunchError> {
    match value.as_deref() {
        None => Ok(false),
        Some(value) if value.is_empty() => Ok(false),
        Some(value)
            if ["1", "true", "yes", "on"]
                .into_iter()
                .any(|accepted| value == OsStr::new(accepted)) =>
        {
            Ok(true)
        }
        Some(value)
            if ["0", "false", "no", "off"]
                .into_iter()
                .any(|accepted| value == OsStr::new(accepted)) =>
        {
            Ok(false)
        }
        Some(_) => Err(LaunchError::usage(
            "SWEETS_SESSION_DEBUG_LOG must be 0 or 1",
        )),
    }
}

struct LaunchError {
    code: u8,
    message: String,
}

impl LaunchError {
    fn failure(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::parse_debug_log;

    #[test]
    fn debug_log_values_match_the_launcher_contract() {
        for value in ["1", "true", "yes", "on"] {
            assert!(parse_debug_log(Some(OsString::from(value))).is_ok_and(|parsed| parsed));
        }
        for value in ["", "0", "false", "no", "off"] {
            assert!(parse_debug_log(Some(OsString::from(value))).is_ok_and(|parsed| !parsed));
        }
        assert!(parse_debug_log(Some(OsString::from("TRUE"))).is_err());
    }
}
